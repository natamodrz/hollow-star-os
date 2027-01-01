/* Checks the POSIX layer of libdelta-posix (TBA-7 stage 2). Started as "PosixTest child", it is
 * the program on the other end of the pipes. Prints "POSIX OK" when everything works. */
#include <ctype.h>
#include <delta/audio.h>
#include <delta/window.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <pthread.h>
#include <pty.h>
#include <pwd.h>
#include <sched.h>
#include <search.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/inotify.h>
#include <sys/msg.h>
#include <sys/select.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/un.h>
#include <sys/utsname.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <wchar.h>
#include <wctype.h>

#define SELF "/system/apps/PosixTest.hsapp"

static int failures;

static void check(int ok, const char *what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failures++;
}

/* Sends `text` with `count` descriptors. */
static ssize_t send_fds(int to, const char *text, const int *fds, int count) {
    char control[CMSG_SPACE(4 * sizeof(int))] = {0};
    struct iovec part = {(void *)text, strlen(text)};
    struct msghdr message = {0};
    message.msg_iov = &part;
    message.msg_iovlen = 1;
    message.msg_control = control;
    message.msg_controllen = CMSG_SPACE(count * sizeof(int));
    struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
    cmsg->cmsg_level = SOL_SOCKET;
    cmsg->cmsg_type = SCM_RIGHTS;
    cmsg->cmsg_len = CMSG_LEN(count * sizeof(int));
    memcpy(CMSG_DATA(cmsg), fds, count * sizeof(int));
    return sendmsg(to, &message, 0);
}

/* Receives at most `room` bytes and up to `most` descriptors; returns how many came. */
static int receive_fds(int from, char *text, size_t room, int *fds, int most, int *flags) {
    char control[CMSG_SPACE(4 * sizeof(int))] = {0};
    struct iovec part = {text, room - 1};
    struct msghdr message = {0};
    message.msg_iov = &part;
    message.msg_iovlen = 1;
    message.msg_control = control;
    message.msg_controllen = most ? CMSG_LEN(most * sizeof(int)) : 0;
    ssize_t len = recvmsg(from, &message, 0);
    if (len < 0) return -1;
    text[len] = 0;
    if (flags) *flags = message.msg_flags;
    struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
    if (!cmsg || cmsg->cmsg_type != SCM_RIGHTS) return 0;
    int count = (int)((cmsg->cmsg_len - CMSG_LEN(0)) / sizeof(int));
    memcpy(fds, CMSG_DATA(cmsg), count * sizeof(int));
    return count;
}

static long now_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec * 1000L + now.tv_nsec / 1000000L;
}

#define SOCKET_PATH "/user/posix-socket"
#define PASSED_PATH "/user/posix-passed.txt"

/* The other program of `local_sockets`. Ends with 0 when everything works. */
static int socket_client(const struct sockaddr_un *address) {
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (connect(fd, (const struct sockaddr *)address, sizeof *address) != 0) return 1;
    int ends[2];
    if (pipe(ends) != 0) return 2;
    int file = open(PASSED_PATH, O_RDWR | O_CREAT | O_TRUNC, 0644);
    if (write(file, "from the client", 15) != 15) return 3;
    lseek(file, 5, SEEK_SET);
    int fds[2] = {ends[1], file};
    /* The message with descriptors is read alone, whatever is around it. */
    if (write(fd, "before", 6) != 6 || send_fds(fd, "with", fds, 2) != 4 ||
        write(fd, "after", 5) != 5)
        return 4;
    close(ends[1]);
    close(file);
    char text[32] = {0};
    /* The other program writes to the pipe, and its end closes with the last copy. */
    size_t got = 0;
    ssize_t len;
    while ((len = read(ends[0], text + got, sizeof text - 1 - got)) > 0) got += len;
    if (strcmp(text, "through the passed pipe") != 0) return 5;
    /* More than the pipe holds. */
    char block[1000];
    memset(block, 'x', sizeof block);
    for (int i = 0; i < 20; i++)
        if (send(fd, block, sizeof block, 0) != (ssize_t)sizeof block) return 6;
    shutdown(fd, SHUT_WR);
    if (read(fd, text, sizeof text) != 3 || memcmp(text, "bye", 3) != 0) return 7;
    return 0;
}

static void local_sockets(void) {
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    strcpy(address.sun_path, SOCKET_PATH);
    struct sockaddr *any = (struct sockaddr *)&address;
    unlink(SOCKET_PATH);

    int other = socket(AF_UNIX, SOCK_STREAM, 0);
    check(connect(other, any, sizeof address) == -1 && errno == ENOENT, "connect without a file");
    int server = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    check(server >= 0 && bind(server, any, sizeof address) == 0, "bind of AF_UNIX");
    check(connect(other, any, sizeof address) == -1 && errno == ECONNREFUSED,
          "connect before listen");
    check(bind(other, any, sizeof address) == -1 && errno == EADDRINUSE, "bind to a used name");
    check(listen(server, 4) == 0, "listen");

    struct pollfd wait = {.fd = server, .events = POLLIN};
    long start = now_ms();
    int ready = poll(&wait, 1, 150);
    long passed = now_ms() - start;
    check(ready == 0 && passed >= 140 && passed < 1000, "poll waits for a connection");
    fcntl(server, F_SETFL, O_NONBLOCK);
    check(accept(server, NULL, NULL) == -1 && errno == EAGAIN, "accept with O_NONBLOCK");

    fflush(stdout);
    pid_t child = fork();
    if (child == 0) _exit(socket_client(&address));
    ready = poll(&wait, 1, 5000);
    int peer = accept4(server, NULL, NULL, SOCK_CLOEXEC);
    check(ready == 1 && wait.revents == POLLIN && peer >= 0, "poll and accept");
    struct ucred who = {0};
    socklen_t length = sizeof who;
    check(getsockopt(peer, SOL_SOCKET, SO_PEERCRED, &who, &length) == 0 && who.pid == child,
          "SO_PEERCRED");

    char text[64];
    int fds[4] = {-1, -1, -1, -1};
    int count = receive_fds(peer, text, sizeof text, fds, 4, NULL);
    check(count == 0 && strcmp(text, "before") == 0, "message before the descriptors");
    count = receive_fds(peer, text, sizeof text, fds, 4, NULL);
    check(count == 2 && strcmp(text, "with") == 0, "SCM_RIGHTS from another program");
    if (count == 2) {
        check(write(fds[0], "through the passed pipe", 23) == 23, "write to the passed pipe");
        memset(text, 0, sizeof text);
        check(read(fds[1], text, 63) == 10 && strcmp(text, "the client") == 0,
              "read the passed file from its place");
        close(fds[0]);
        close(fds[1]);
    }
    memset(text, 0, sizeof text);
    check(read(peer, text, 5) == 5 && strcmp(text, "after") == 0, "message after them");
    long total = 0;
    ssize_t len;
    char block[700];
    while ((len = recv(peer, block, sizeof block, 0)) > 0) total += len;
    check(len == 0 && total == 20000, "a long stream until shutdown");
    check(send(peer, "bye", 3, 0) == 3, "the other direction stays open");
    int status = -1;
    waitpid(child, &status, 0);
    check(WIFEXITED(status) && WEXITSTATUS(status) == 0, "the program at the other end");
    if (status) printf("     it ended with %d\n", WEXITSTATUS(status));
    wait = (struct pollfd){.fd = peer, .events = POLLIN | POLLOUT};
    check(poll(&wait, 1, 1000) == 1 && (wait.revents & POLLHUP), "POLLHUP after its end");
    check(send(peer, "x", 1, MSG_NOSIGNAL) == -1 && errno == EPIPE, "EPIPE after its end");
    close(peer);

    /* A full socket, descriptors without room, and descriptors that nobody reads. */
    int pair[2], ends[2];
    int made = socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, pair) == 0 && pipe(ends) == 0;
    check(made, "socketpair with SOCK_NONBLOCK");
    if (made) {
        check(read(pair[0], text, 1) == -1 && errno == EAGAIN, "read with O_NONBLOCK");
        memset(block, 'y', sizeof block);
        for (total = 0; (len = write(pair[0], block, sizeof block)) > 0;) total += len;
        wait = (struct pollfd){.fd = pair[0], .events = POLLOUT};
        check(len == -1 && errno == EAGAIN && total > 0 && poll(&wait, 1, 0) == 0,
              "a full socket is not ready");
        while (total > 0 && (len = read(pair[1], block, sizeof block)) > 0) total -= len;
        check(total == 0 && poll(&wait, 1, 0) == 1, "and is again when it was read");
        int flags = 0;
        send_fds(pair[0], "cut", &ends[1], 1);
        count = receive_fds(pair[1], text, sizeof text, fds, 0, &flags);
        check(count == 0 && strcmp(text, "cut") == 0 && (flags & MSG_CTRUNC), "MSG_CTRUNC");
        send_fds(pair[0], "lost", &ends[1], 1);
        close(pair[0]);
        close(pair[1]);
        close(ends[1]);
        /* With a writer left somewhere this would wait for ever. */
        wait = (struct pollfd){.fd = ends[0], .events = POLLIN};
        check(poll(&wait, 1, 1000) == 1 && read(ends[0], text, 1) == 0,
              "descriptors that nobody took are closed");
        close(ends[0]);
    }

    close(server);
    check(connect(other, any, sizeof address) == -1 && errno == ECONNREFUSED,
          "connect after the end of the server");
    unlink(SOCKET_PATH);
    unlink(PASSED_PATH);

    /* A name without a file. */
    address.sun_path[0] = 0;
    strcpy(address.sun_path + 1, "posix-test");
    length = sizeof(sa_family_t) + 11;
    server = socket(AF_UNIX, SOCK_STREAM, 0);
    int fine = bind(server, any, length) == 0 && listen(server, 1) == 0 &&
               connect(other, any, length) == 0;
    peer = fine ? accept(server, NULL, NULL) : -1;
    struct iovec parts[2] = {{"two ", 4}, {"parts", 5}};
    memset(text, 0, sizeof text);
    check(peer >= 0 && writev(other, parts, 2) == 9 && read(peer, text, 63) > 0 &&
              strncmp(text, "two ", 4) == 0,
          "a name that starts with 0, and writev");
    close(peer);
    close(other);
    close(server);
}

/* The other program of `shared_memory`: gets a memfd over a socket, as a Wayland server does. */
static int memory_peer(int from) {
    char text[16];
    int fd = -1;
    if (receive_fds(from, text, sizeof text, &fd, 1, NULL) != 1) return 1;
    struct stat info;
    if (fstat(fd, &info) != 0 || info.st_size != 10000) return 2;
    char *map = mmap(NULL, 10000, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (map == MAP_FAILED || strcmp(map + 9000, "from the parent") != 0) return 3;
    strcpy(map + 100, "from the child");
    if (write(from, "1", 1) != 1 || read(from, text, 1) != 1) return 4;
    /* Meanwhile the other one has made it larger. */
    map = mremap(map, 10000, 50000, MREMAP_MAYMOVE);
    if (map == MAP_FAILED || strcmp(map + 40000, "behind the old end") != 0 ||
        strcmp(map + 100, "from the child") != 0)
        return 5;
    map[49999] = 'z';
    return write(from, "2", 1) == 1 ? 0 : 6;
}

static void shared_memory(void) {
    char text[32] = {0};
    int fd = memfd_create("test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    struct stat info;
    check(fd >= 0 && fstat(fd, &info) == 0 && info.st_size == 0, "memfd_create");
    check(ftruncate(fd, 10000) == 0 && fstat(fd, &info) == 0 && info.st_size == 10000,
          "ftruncate of a memfd");
    char *map = mmap(NULL, 10000, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    check(map != MAP_FAILED && map[0] == 0 && map[9999] == 0, "mmap of a memfd");
    if (map == MAP_FAILED) return;
    strcpy(map + 9000, "from the parent");
    lseek(fd, 9000, SEEK_SET);
    check(read(fd, text, 16) == 16 && strcmp(text, "from the parent") == 0 &&
              write(fd, "here", 5) == 5 && strcmp(map + 9016, "here") == 0,
          "read and write see the same bytes");
    char *copy = mmap(NULL, 10000, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    copy[9000] = 'X';
    check(strcmp(copy + 9001, "rom the parent") == 0 && map[9000] == 'f', "MAP_PRIVATE is a copy");
    munmap(copy, 10000);
    errno = 0;
    check(mmap(NULL, 4096, PROT_READ, MAP_SHARED, fd, 12288) == MAP_FAILED && errno == EINVAL,
          "nothing behind the end");

    int pair[2];
    socketpair(AF_UNIX, SOCK_STREAM, 0, pair);
    fflush(stdout);
    pid_t child = fork();
    if (child == 0) {
        close(fd);
        close(pair[0]);
        _exit(memory_peer(pair[1]));
    }
    close(pair[1]);
    check(send_fds(pair[0], "fd", &fd, 1) == 2 && read(pair[0], text, 1) == 1 &&
              strcmp(map + 100, "from the child") == 0,
          "two programs share a memfd");
    check(ftruncate(fd, 50000) == 0, "a mapped memfd grows");
    char *larger = mmap(NULL, 50000, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    check(larger != MAP_FAILED && larger != map && strcmp(larger + 9000, "from the parent") == 0,
          "and is mapped whole again");
    if (larger != MAP_FAILED) {
        strcpy(larger + 40000, "behind the old end");
        map[5] = 'q';
        int same = larger[5] == 'q';
        check(write(pair[0], "x", 1) == 1 && read(pair[0], text, 1) == 1 &&
                  larger[49999] == 'z' && same,
              "both maps are the same memory");
    }
    int status = -1;
    waitpid(child, &status, 0);
    check(status == 0, "mremap in the other program");
    if (status) printf("     it ended with %d\n", WEXITSTATUS(status));
    close(pair[0]);
    check(munmap(map, 10000) == 0 && larger[49999] == 'z', "one map ends, the other stays");
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK) == 0 && ftruncate(fd, 10) == -1 &&
              errno == EPERM && (fcntl(fd, F_GET_SEALS) & F_SEAL_SHRINK),
          "F_SEAL_SHRINK");
    close(fd);
    check(larger[49999] == 'z', "a map stays after close");
    munmap(larger, 50000);

    int *shared = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    check(shared != MAP_FAILED, "mmap MAP_SHARED | MAP_ANONYMOUS");
    if (shared != MAP_FAILED) {
        *shared = 1;
        fflush(stdout);
        child = fork();
        if (child == 0) {
            *shared += 41;
            _exit(0);
        }
        waitpid(child, NULL, 0);
        check(*shared == 42, "MAP_SHARED after fork");
        munmap(shared, 4096);
    }

    /* A name: the other program opens it by itself. */
    shm_unlink("/posix-test-name");
    check(shm_open("/posix-test-name", O_RDWR, 0) == -1 && errno == ENOENT, "shm_open without it");
    fd = shm_open("/posix-test-name", O_RDWR | O_CREAT | O_EXCL, 0600);
    check(fd >= 0 && write(fd, "abc", 4) == 4, "shm_open");
    fflush(stdout);
    child = fork();
    if (child == 0) {
        int own = shm_open("/posix-test-name", O_RDWR, 0);
        char *bytes = mmap(NULL, 4, PROT_READ | PROT_WRITE, MAP_SHARED, own, 0);
        if (bytes == MAP_FAILED || strcmp(bytes, "abc") != 0) _exit(1);
        bytes[1] = 'Q';
        _exit(0);
    }
    status = -1;
    waitpid(child, &status, 0);
    lseek(fd, 0, SEEK_SET);
    check(status == 0 && read(fd, text, 4) == 4 && strcmp(text, "aQc") == 0,
          "two programs with one name");
    close(fd);
    check(shm_unlink("/posix-test-name") == 0 && shm_unlink("/posix-test-name") == -1,
          "shm_unlink");
}

static void set_timer(int fd, long first, long every) {
    struct itimerspec times = {{every / 1000, every % 1000 * 1000000},
                               {first / 1000, first % 1000 * 1000000}};
    timerfd_settime(fd, 0, &times, NULL);
}

static void *late_write(void *arg) {
    usleep(100000);
    eventfd_write(*(int *)arg, 5);
    return NULL;
}

/* Ends of programs that were killed close by themselves. */
static void killed_programs(void) {
    int fds[2], pair[2];
    char byte;
    check(pipe(fds) == 0 && socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0, "a pipe and a pair");
    pid_t pid = fork();
    if (pid == 0) {
        close(fds[0]);
        close(pair[0]);
        write(fds[1], "x", 1);
        for (;;) pause();
    }
    close(fds[1]);
    close(pair[1]);
    check(read(fds[0], &byte, 1) == 1 && byte == 'x', "the other program runs");
    struct pollfd wait = {.fd = pair[0], .events = POLLIN};
    check(poll(&wait, 1, 1500) == 0, "its ends stay open");
    kill(pid, SIGKILL);
    waitpid(pid, NULL, 0);
    long start = now_ms();
    check(read(fds[0], &byte, 1) == 0, "the end of a pipe of a killed program");
    check(poll(&wait, 1, 3000) == 1 && read(pair[0], &byte, 1) == 0,
          "and of its socket");
    check(now_ms() - start < 2500, "soon");
    close(fds[0]);
    close(pair[0]);
}

static void events(void) {
    eventfd_t value = 0;
    int event = eventfd(3, EFD_NONBLOCK);
    check(event >= 0 && eventfd_write(event, 4) == 0 && eventfd_read(event, &value) == 0 &&
              value == 7 && eventfd_read(event, &value) == -1 && errno == EAGAIN,
          "eventfd");
    int some = eventfd(2, EFD_NONBLOCK | EFD_SEMAPHORE);
    check(eventfd_read(some, &value) == 0 && value == 1 && eventfd_read(some, &value) == 0 &&
              eventfd_read(some, &value) == -1,
          "EFD_SEMAPHORE");
    close(some);

    int timer = timerfd_create(CLOCK_MONOTONIC, TFD_CLOEXEC);
    long start = now_ms();
    set_timer(timer, 100, 50);
    int read_ok = read(timer, &value, 8) == 8 && value == 1;
    long passed = now_ms() - start;
    check(read_ok && passed >= 95 && passed < 600, "timerfd");
    usleep(230000);
    check(read(timer, &value, 8) == 8 && value >= 4 && value < 20, "ends of a timer add up");
    struct itimerspec left;
    check(timerfd_gettime(timer, &left) == 0 && left.it_interval.tv_nsec == 50000000,
          "timerfd_gettime");
    set_timer(timer, 0, 0);
    struct pollfd wait = {.fd = timer, .events = POLLIN};
    check(poll(&wait, 1, 120) == 0, "a stopped timer");
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    int clock = timerfd_create(CLOCK_REALTIME, TFD_NONBLOCK);
    struct itimerspec at = {{0, 0}, {now.tv_sec + 1, now.tv_nsec}};
    timerfd_settime(clock, TFD_TIMER_ABSTIME, &at, NULL);
    wait.fd = clock;
    check(poll(&wait, 1, 300) == 0 && poll(&wait, 1, 3000) == 1, "TFD_TIMER_ABSTIME");
    close(clock);

    int list = epoll_create1(EPOLL_CLOEXEC);
    struct epoll_event got[4], one = {.events = EPOLLIN, .data.u64 = 0x1234567890abcdefULL};
    check(epoll_ctl(list, EPOLL_CTL_ADD, event, &one) == 0 &&
              epoll_ctl(list, EPOLL_CTL_ADD, event, &one) == -1 && errno == EEXIST,
          "epoll_ctl");
    start = now_ms();
    check(epoll_wait(list, got, 4, 100) == 0 && now_ms() - start >= 95, "epoll_wait waits");
    pthread_t thread;
    pthread_create(&thread, NULL, late_write, &event);
    start = now_ms();
    int count = epoll_wait(list, got, 4, 3000);
    passed = now_ms() - start;
    check(count == 1 && got[0].data.u64 == 0x1234567890abcdefULL && got[0].events == EPOLLIN &&
              passed < 1000,
          "another thread wakes epoll_wait");
    pthread_join(thread, NULL);
    check(epoll_wait(list, got, 4, 0) == 1, "it is ready until it is read");
    wait = (struct pollfd){.fd = list, .events = POLLIN};
    check(poll(&wait, 1, 0) == 1, "poll of an epoll descriptor");
    eventfd_read(event, &value);
    check(poll(&wait, 1, 0) == 0 && epoll_wait(list, got, 4, 0) == 0, "and not after that");

    one.events = EPOLLIN | EPOLLET;
    epoll_ctl(list, EPOLL_CTL_MOD, event, &one);
    eventfd_write(event, 1);
    check(epoll_wait(list, got, 4, 1000) == 1 && epoll_wait(list, got, 4, 50) == 0,
          "EPOLLET reports once");
    eventfd_write(event, 1);
    check(epoll_wait(list, got, 4, 1000) == 1, "EPOLLET reports what is new");
    eventfd_read(event, &value);
    one.events = EPOLLIN | EPOLLONESHOT;
    epoll_ctl(list, EPOLL_CTL_MOD, event, &one);
    eventfd_write(event, 1);
    check(epoll_wait(list, got, 4, 1000) == 1 && epoll_wait(list, got, 4, 50) == 0,
          "EPOLLONESHOT");
    set_timer(timer, 80, 0);
    one = (struct epoll_event){.events = EPOLLIN, .data.fd = timer};
    epoll_ctl(list, EPOLL_CTL_ADD, timer, &one);
    check(epoll_wait(list, got, 4, 2000) == 1 && got[0].data.fd == timer, "a timer in epoll");
    close(timer);
    check(epoll_wait(list, got, 4, 0) == 0 && epoll_ctl(list, EPOLL_CTL_DEL, event, NULL) == 0,
          "close takes it out of epoll");
    int file = open(SELF "/exec", O_RDONLY);
    check(epoll_ctl(list, EPOLL_CTL_ADD, file, &one) == -1 && errno == EPERM, "no files in epoll");
    close(file);
    close(list);

    /* More than 32 descriptors, all of them waited for. */
    int many[60], made = 0;
    list = epoll_create1(0);
    while (made < 60 && (many[made] = eventfd(0, EFD_NONBLOCK)) >= 0) {
        one = (struct epoll_event){.events = EPOLLIN, .data.fd = many[made]};
        if (epoll_ctl(list, EPOLL_CTL_ADD, many[made], &one) != 0) break;
        made++;
    }
    int right = made == 60;
    for (int i = 0; right && i < made; i += 13) {
        eventfd_write(many[i], 1);
        right = epoll_wait(list, got, 4, 500) == 1 && got[0].data.fd == many[i];
        eventfd_read(many[i], &value);
    }
    check(right, "60 descriptors in epoll");
    fd_set set;
    FD_ZERO(&set);
    if (made == 60) {
        eventfd_write(many[59], 1);
        FD_SET(many[59], &set);
        struct timeval none = {0, 0};
        check(select(many[59] + 1, &set, NULL, NULL, &none) == 1 && FD_ISSET(many[59], &set),
              "select of a high descriptor");
    }
    while (made > 0) close(many[--made]);
    close(list);
    close(event);
}

static void *fpu_worker(void *arg) {
    double seed = *(double *)arg;
    double acc = seed;
    for (int i = 1; i <= 500; i++) {
        double a = sin(acc * 0.01 + (double)i * 0.003);
        double b = cos(acc * 0.01 + (double)i * 0.003);
        acc += (a * a + b * b) * 0.5;
        if ((i & 31) == 0) sched_yield();
    }
    *(double *)arg = acc;
    return arg;
}

/* Reads the pipe to its end; writes upper-case text to stdout; ends with 7. */
static pthread_mutex_t test_mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_once_t test_once = PTHREAD_ONCE_INIT;
static pthread_key_t test_key;
static int test_once_count;
static int test_shared_sum;

static void init_once_fn(void) { test_once_count++; }

static void *worker_thread(void *arg) {
    int val = *(int *)arg;
    pthread_once(&test_once, init_once_fn);
    pthread_setspecific(test_key, arg);
    for (int i = 0; i < 16; i++) {
        pthread_mutex_lock(&test_mutex);
        test_shared_sum += val;
        pthread_mutex_unlock(&test_mutex);
        if ((i & 7) == 0) pthread_yield();
    }
    return pthread_getspecific(test_key);
}

static int child(int argc, char **argv) {
    char folder[64];
    printf("child: %s, TEST_VAR=%s, folder %s\n", argc > 2 ? argv[2] : "-", getenv("TEST_VAR"),
           getcwd(folder, sizeof folder));
    char text[128];
    ssize_t got, total = 0;
    while ((got = read(0, text + total, sizeof text - 1 - (size_t)total)) > 0) total += got;
    text[total] = 0;
    for (ssize_t i = 0; i < total; i++) text[i] = (char)toupper(text[i]);
    printf("child read: %s", text);
    return 7;
}

/* Started by execl from a copy made by fork: the process id must stay the same. */
static int replaced(char **argv) {
    printf("exec: process %d, expected %s\n", getpid(), argv[2]);
    return getpid() == atoi(argv[2]) ? 9 : 8;
}

/* "say <text> [times]" writes to both outputs, "copy" the input to the output, as cat does. */
static int say(int argc, char **argv) {
    char line[64];
    int times = argc > 3 ? atoi(argv[3]) : 1;
    for (int i = 0; i < times; i++) {
        snprintf(line, sizeof line, "%s\n", argv[2]);
        if (write(1, line, strlen(line)) != (ssize_t)strlen(line)) return 1;
    }
    return argc > 3 || write(2, "error\n", 6) == 6 ? 0 : 1;
}

static int copy(void) {
    char part[7];
    ssize_t got;
    while ((got = read(0, part, sizeof part)) > 0)
        if (write(1, part, (size_t)got) != got) return 1;
    return got < 0;
}

/* Starts this program as a shell does: a copy that opens `name` (if any) at descriptor `fd`. */
static pid_t start_with(const char *name, int flags, int fd, const char *what, const char *text,
                        const char *times) {
    pid_t pid = fork();
    if (pid) return pid;
    if (name) {
        int opened = open(name, flags, 0644);
        if (opened < 0) _exit(98);
        dup2(opened, fd);
        if (fd == 1) dup2(1, 2);
        close(opened);
    }
    execl(SELF, "PosixTest", what, text, times, (char *)NULL);
    _exit(99);
}

static int ended_well(pid_t pid) {
    int status = -1;
    return pid > 0 && waitpid(pid, &status, 0) == pid && WIFEXITED(status) && !WEXITSTATUS(status);
}

static int holds(const char *name, const char *wanted) {
    char text[256] = "";
    int fd = open(name, O_RDONLY);
    ssize_t got = fd < 0 ? -1 : read(fd, text, sizeof text - 1);
    if (fd >= 0) close(fd);
    if (got == (ssize_t)strlen(wanted) && !memcmp(text, wanted, strlen(wanted))) return 1;
    printf("  %s has %d bytes: \"%s\"\n", name, (int)got, text);
    return 0;
}

enum { MANY = 3000 };

/* The other half of `arguments`. */
static int arguments_came(int argc, char **argv) {
    const char *variable = getenv("POSIX_TEST");
    if (argc == 6) return argv[2][0] || strcmp(argv[3], "a b") || argv[4][0] || argv[5][0] || argv[6];
    if (argc != MANY + 2 || argv[argc] || !variable || strcmp(variable, "yes") || argv[3][0]) return 2;
    for (int i = 4; i < argc; i++)
        if (atoi(argv[i]) != i || strlen(argv[i]) != 12) return 3;
    return 0;
}

/* Empty arguments, and more of them than fit into a page. */
static void arguments(void) {
    static char text[MANY + 2][16], *all[MANY + 3] = {"PosixTest", "arguments"};
    char *few[] = {"PosixTest", "arguments", "", "a b", "", "", NULL};
    pid_t pid = fork();
    if (pid == 0) _exit(execv(SELF, few));
    check(ended_well(pid), "empty arguments");
    for (int i = 2; i < MANY + 2; i++) snprintf(all[i] = text[i], sizeof *text, "%012d", i);
    all[3] = "";
    setenv("POSIX_TEST", "yes", 1);
    if ((pid = fork()) == 0) _exit(execv(SELF, all));
    check(ended_well(pid), "36 KB of arguments with execv");
    int error = posix_spawn(&pid, SELF, NULL, NULL, all, environ);
    check(!error && ended_well(pid), "36 KB of arguments with posix_spawn");
    static char *too_many[300], much[10000];
    memset(much, 'x', sizeof much - 1);
    for (int i = 0; i < 299; i++) too_many[i] = much;
    check(execv(SELF, too_many) == -1 && errno == E2BIG, "too many arguments");
    unsetenv("POSIX_TEST");
    /* Package managers start empty and short scripts without a first line for the shell. */
    const char *script = "/user/posix-script";
    char *words[] = {(char *)script, "7", NULL};
    FILE *file = fopen(script, "w");
    if (file) fputs("exit $1\n", file), fclose(file);
    check(file && execv(script, words) == -1 && errno == ENOEXEC, "a text is no program for execv");
    int status = 0;
    if ((pid = fork()) == 0) _exit(execvp(script, words));
    check(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 7,
          "execvp gives a text to the shell");
    unlink(script);
}

/* The time goes on evenly, also from one program to the next. */
static void clocks(void) {
    struct timespec last = {0}, now;
    int back = 0, parts = 0;
    for (int i = 0; i < 40; i++) {
        clock_gettime(CLOCK_REALTIME, &now);
        back += now.tv_sec < last.tv_sec || (now.tv_sec == last.tv_sec && now.tv_nsec < last.tv_nsec);
        parts += now.tv_nsec / 100000000 != last.tv_nsec / 100000000;
        last = now;
        usleep(30000);
    }
    check(!back && parts > 5, "the clock never goes back");
    int ends[2];
    long times[2] = {0};
    if (pipe(ends)) return;
    pid_t pid = fork();
    if (pid == 0) {
        char *self[] = {"PosixTest", "time", NULL};
        dup2(ends[1], 1);
        _exit(execv(SELF, self));
    }
    clock_gettime(CLOCK_REALTIME, &now);
    times[0] = now.tv_sec * 1000L + now.tv_nsec / 1000000;
    check(read(ends[0], &times[1], sizeof *times) == sizeof *times && ended_well(pid) &&
              times[1] - times[0] >= -20 && times[1] - times[0] < 900,
          "another program has the same time");
    close(ends[0]);
    close(ends[1]);
}

#define NEW (O_WRONLY | O_CREAT | O_TRUNC)

/* Files that a shell opens for the programs it starts. */
static void redirections(void) {
    const char *out = "posix;100%.txt", *other = "posix-two.txt";
    check(ended_well(start_with(out, NEW, 1, "say", "one", NULL)) && holds(out, "one\nerror\n"),
          "exec with > file 2>&1");
    check(ended_well(start_with(out, O_WRONLY | O_CREAT | O_APPEND, 1, "say", "two", NULL)) &&
              holds(out, "one\nerror\ntwo\nerror\n"),
          "exec with >> file");
    check(ended_well(start_with(out, NEW, 1, "say", "3", "1")) && holds(out, "3\n"),
          "exec with > over a longer file");

    /* (echo a; program; echo c; program) > file */
    int saved = dup(1), saved_error = dup(2);
    int fd = open(out, NEW, 0644);
    dup2(fd, 1);
    close(fd);
    int good = write(1, "a\n", 2) == 2;
    good &= ended_well(start_with(NULL, 0, 0, "say", "b", "1"));
    good &= write(1, "c\n", 2) == 2;
    good &= ended_well(start_with(NULL, 0, 0, "say", "d", "1"));
    pid_t pid = fork();
    if (pid == 0) _exit(write(1, "e\n", 2) != 2);
    good &= ended_well(pid);
    good &= lseek(1, 0, SEEK_CUR) == 10;
    dup2(saved, 1);
    check(good && holds(out, "a\nb\nc\nd\ne\n"), "programs that write to one file in turn");

    /* Two at the same time, and one that is still writing when this program closes the file. */
    fd = open(other, NEW, 0644);
    dup2(fd, 1);
    close(fd);
    pid_t first = start_with(NULL, 0, 0, "say", "first", "300");
    pid_t second = start_with(NULL, 0, 0, "say", "again", "300");
    dup2(saved, 1);
    good = ended_well(first) & ended_well(second);
    struct stat info;
    check(good && stat(other, &info) == 0 && info.st_size == 3600, "two programs with one file");

    /* (read; program; read) < file, the output into another file. */
    int saved_input = dup(0);
    char text[8] = "";
    fd = open(out, O_RDONLY);
    dup2(fd, 0);
    close(fd);
    good = read(0, text, 4) == 4 && !memcmp(text, "a\nb\n", 4);
    good &= ended_well(start_with(other, NEW, 1, "copy", NULL, NULL));
    good &= read(0, text, 4) == 0 && lseek(0, 2, SEEK_SET) == 2 && read(0, text, 2) == 2 &&
            text[0] == 'b';
    dup2(saved_input, 0);
    close(saved_input);
    check(good && holds(other, "c\nd\ne\n"), "exec with < file from the place reached");
    check(ended_well(start_with(out, O_RDONLY, 0, "copy", NULL, NULL)), "exec with < file");

    /* posix_spawn passes them on too. */
    fd = open(out, NEW, 0644);
    good = write(fd, "x\n", 2) == 2;
    posix_spawn_file_actions_t actions;
    posix_spawn_file_actions_init(&actions);
    posix_spawn_file_actions_adddup2(&actions, fd, 1);
    char *arguments[] = {"PosixTest", "say", "y", "1", NULL};
    good &= posix_spawn(&pid, SELF, &actions, NULL, arguments, environ) == 0 && ended_well(pid);
    posix_spawn_file_actions_destroy(&actions);
    good &= write(fd, "z\n", 2) == 2 && fstat(fd, &info) == 0 && info.st_size == 6;
    close(fd);
    check(good && holds(out, "x\ny\nz\n"), "posix_spawn with an open file");

    /* /dev/null, also for programs that are started: only the errors reach the file. */
    fd = open("/dev/null", O_RDWR | O_CREAT | O_TRUNC, 0644);
    good = fd >= 0 && write(fd, "gone", 4) == 4 && read(fd, text, 4) == 0 &&
           stat("/dev/null", &info) == 0 && S_ISCHR(info.st_mode) && !access("/dev/null", W_OK);
    close(fd);
    check(good, "/dev/null");
    fd = open(out, NEW, 0644);
    dup2(fd, 2);
    close(fd);
    fd = open("/dev/null", O_WRONLY);
    dup2(fd, 1);
    close(fd);
    good = ended_well(start_with(NULL, 0, 0, "say", "unseen", NULL));
    dup2(saved, 1);
    dup2(saved_error, 2);
    check(good && holds(out, "error\n"), "exec with > /dev/null");
    check(ended_well(start_with("/dev/null", O_RDONLY, 0, "copy", NULL, NULL)),
          "exec with < /dev/null");
    close(saved);
    close(saved_error);
    unlink(out);
    unlink(other);
}

static int copied = 1;

static int volatile caught;
static void on_signal(int number) { caught = number; }
static int volatile rings;
static void on_alarm(int number) {
    (void)number;
    rings++;
}

static long ms_since(const struct timespec *start) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (now.tv_sec - start->tv_sec) * 1000 + (now.tv_nsec - start->tv_nsec) / 1000000;
}

int console_refused(void); /* src/main.rs */

/* Files in memory and with a name of their own, as programs with Wayland use them. */
static void memory_files(void) {
    char *text = NULL;
    size_t len = 99;
    FILE *file = open_memstream(&text, &len);
    check(file && fflush(file) == 0 && len == 0 && text && !*text, "open_memstream");
    if (file) {
        for (int i = 0; i < 1000; i++) fprintf(file, "%d,", i);
        fputc('!', file);
        check(fflush(file) == 0 && len == 3891 && !strncmp(text, "0,1,2,", 6), "text grows in memory");
        fputs("end", file);
        check(fwrite("s", 1, 1, file) == 1 && fclose(file) == 0 && len == 3895, "fclose of it");
        check(!strcmp(text + len - 9, "999,!ends"), "all of the text");
        free(text);
    }
    char name[] = "/user/posix-XXXXXX";
    int fd = mkostemp(name, O_CLOEXEC);
    check(fd >= 0 && (fcntl(fd, F_GETFD) & FD_CLOEXEC) && !strstr(name, "XXXXXX"), "mkostemp");
    if (fd >= 0) {
        close(fd);
        unlink(name);
    }
    sigset_t block, before, now;
    sigemptyset(&block);
    sigaddset(&block, SIGUSR2);
    int set = pthread_sigmask(SIG_BLOCK, &block, &before);
    pthread_sigmask(SIG_SETMASK, &before, &now);
    check(set == 0 && sigismember(&now, SIGUSR2) && !sigismember(&before, SIGUSR2), "pthread_sigmask");
}

static volatile sig_atomic_t window_changed;

static void on_window_change(int number) {
    (void)number;
    window_changed = 1;
}

/* The program on a pseudoterminal: "PosixTest terminal". */
static int on_terminal(void) {
    char line[64];
    struct winsize size = {0, 0, 0, 0};
    struct sigaction change = {0};
    change.sa_handler = on_window_change;
    sigaction(SIGWINCH, &change, NULL);
    ioctl(0, TIOCGWINSZ, &size);
    printf("tty %d%d%d, %dx%d\n", isatty(0), isatty(1), isatty(2), size.ws_col, size.ws_row);
    fflush(stdout);
    ssize_t got = read(0, line, sizeof line);
    printf("line %d %.*s", (int)got, (int)(got > 0 ? got : 0), line);
    fflush(stdout);
    for (int i = 0; i < 200 && !window_changed; i++) usleep(10000);
    ioctl(0, TIOCGWINSZ, &size);
    struct termios keys;
    tcgetattr(0, &keys);
    cfmakeraw(&keys);
    tcsetattr(0, TCSANOW, &keys);
    printf("changed %d, %dx%d\n", (int)window_changed, size.ws_col, size.ws_row);
    fflush(stdout);
    char key = 0;
    got = read(0, &key, 1);
    printf("key %d %d;", (int)got, key);
    fflush(stdout);
    keys.c_lflag |= ISIG;
    tcsetattr(0, TCSANOW, &keys);
    printf("wait;");
    fflush(stdout);
    for (;;) pause();
}

/* Reads from a pseudoterminal until `end` comes, at most five seconds. */
static int hears(int master, const char *end, char *all, size_t room) {
    size_t len = 0;
    all[0] = 0;
    while (len + 1 < room && !strstr(all, end)) {
        struct pollfd wait = {master, POLLIN, 0};
        int ready = poll(&wait, 1, 5000);
        if (ready < 0 && errno == EINTR) continue;
        if (ready <= 0) break;
        ssize_t got = read(master, all + len, room - 1 - len);
        if (got < 0 && errno == EINTR) continue;
        if (got <= 0) break;
        len += (size_t)got;
        all[len] = 0;
    }
    return strstr(all, end) != NULL;
}

/* Pseudoterminals, as terminals from Linux use them. */
static void pseudoterminals(void) {
    char all[512];
    struct winsize size = {30, 100, 0, 0};
    int master = -1, status = 0;
    pid_t pid = forkpty(&master, NULL, NULL, &size);
    if (pid == 0) {
        execl(SELF, "PosixTest", "terminal", NULL);
        _exit(127);
    }
    check(pid > 0 && master >= 0 && !isatty(master), "forkpty");
    if (pid <= 0) return;
    check(hears(master, "\n", all, sizeof all) && !strcmp(all, "tty 111, 100x30\r\n"), "a terminal with its size");
    write(master, "abX\x7f" "c\r", 6);
    int heard = hears(master, "line 4 abc\r\n", all, sizeof all);
    check(heard && !strncmp(all, "abX", 3), "a typed line, shown and edited");
    size.ws_row = 40;
    size.ws_col = 120;
    check(ioctl(master, TIOCSWINSZ, &size) == 0 && hears(master, "\n", all, sizeof all) &&
              !strcmp(all, "changed 1, 120x40\n"), "TIOCSWINSZ, SIGWINCH and raw output");
    write(master, "\x03", 1);
    check(hears(master, "wait;", all, sizeof all) && !strcmp(all, "key 1 3;wait;"), "Ctrl+C as a key");
    write(master, "\x03", 1);
    check(waitpid(pid, &status, 0) == pid && WIFSIGNALED(status) && WTERMSIG(status) == SIGINT, "Ctrl+C as a signal");
    while (read(master, all, sizeof all) > 0) {}
    struct pollfd over = {master, POLLIN, 0};
    check(poll(&over, 1, 1000) == 1 && (over.revents & POLLHUP), "the end of the terminal");
    close(master);

    /* The terminal goes away, and the exit code of a program. */
    pid = forkpty(&master, NULL, NULL, NULL);
    if (pid == 0) {
        execl(SELF, "PosixTest", "terminal", NULL);
        _exit(127);
    }
    hears(master, "\n", all, sizeof all);
    close(master);
    check(waitpid(pid, &status, 0) == pid && WIFSIGNALED(status) && WTERMSIG(status) == SIGHUP, "SIGHUP when it is closed");
    /* Also before the program is ready. */
    int hung_up = 0;
    for (int i = 0; i < 8; i++) {
        pid = forkpty(&master, NULL, NULL, NULL);
        if (pid == 0) {
            for (;;) pause();
        }
        usleep(i * 2000);
        close(master);
        for (int wait = 0; wait < 400; wait++) {
            pid_t ended = waitpid(pid, &status, WNOHANG);
            if (ended == pid) {
                hung_up += WIFSIGNALED(status) && WTERMSIG(status) == SIGHUP;
                pid = 0;
                break;
            }
            usleep(10000);
        }
        if (pid > 0) {
            kill(pid, SIGKILL);
            waitpid(pid, &status, 0);
        }
    }
    check(hung_up == 8, "SIGHUP when it is closed at once");
    pid = forkpty(&master, NULL, NULL, NULL);
    if (pid == 0) _exit(5);
    check(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 5, "exit code through it");
    close(master);
}

/* What the commands of BusyBox use. */
static void for_commands(void) {
    char text[64] = "";
    FILE *file = popen("echo from the shell; exit 3", "r");
    check(file && fgets(text, sizeof text, file) && !strcmp(text, "from the shell\n"), "popen reads");
    int status = file ? pclose(file) : -1;
    check(WIFEXITED(status) && WEXITSTATUS(status) == 3, "pclose gives the exit code");
    status = system("exit 4");
    check(system(NULL) && WIFEXITED(status) && WEXITSTATUS(status) == 4, "system");
    struct tm when;
    memset(&when, 0, sizeof when);
    const char *end = strptime("Fri, 1 January 2027 09:05 PM!", "%a, %d %B %Y %I:%M %p", &when);
    check(end && *end == '!' && when.tm_year == 127 && when.tm_mon == 0 && when.tm_mday == 1 && when.tm_hour == 21,
          "strptime");
    time_t seconds = mktime(&when);
    gmtime_r(&seconds, &when);
    check(strftime(text, sizeof text, "%V %G %j %A %y %l%p", &when) && !strcmp(text, "53 2026 001 Friday 27  9PM"),
          "strftime");
    snprintf(text, sizeof text, "%.2f|%5.1f|%g|%g|%e|%.0f", 3.14159, -2.25, 0.0001, 1e20, 12345.678, 2.5);
    check(!strcmp(text, "3.14| -2.2|0.0001|1e+20|1.234568e+04|2"), "printf of floating point");
    snprintf(text, sizeof text, "%.20f|%08.3f|%a|%Lg", 0.1, -1.5, 0.75, (long double)0.5);
    check(!strcmp(text, "0.10000000000000000555|-001.500|0x1.8p-1|0.5"), "printf of all digits");
    memset(&when, 0, sizeof when);
    when.tm_year = 126, when.tm_mon = 13, when.tm_mday = 30;
    mktime(&when);
    check(when.tm_year == 127 && when.tm_mon == 2 && when.tm_mday == 2 && when.tm_wday == 2, "mktime in order");
    int sized = open("/user/size.tmp", O_RDWR | O_CREAT | O_TRUNC, 0644);
    struct stat info;
    check(write(sized, "abcdef", 6) == 6 && !ftruncate(sized, 3) && !ftruncate(sized, 5) && !close(sized) &&
              !stat("/user/size.tmp", &info) && info.st_size == 5 && !truncate("/user/size.tmp", 2) &&
              !stat("/user/size.tmp", &info) && info.st_size == 2, "ftruncate and truncate");
    unlink("/user/size.tmp");
    FILE *one = fopen("/user/one.tmp", "w"), *two = fopen("/user/two.tmp", "w");
    check(one && two && fputs("new", one) >= 0 && fputs("old text", two) >= 0 && !fclose(one) && !fclose(two) &&
              !rename("/user/one.tmp", "/user/two.tmp") && access("/user/one.tmp", 0) &&
              !stat("/user/two.tmp", &info) && info.st_size == 3, "rename over a file");
    unlink("/user/two.tmp");
    struct stat other;
    int same = open("/system/etc/../bin/bash", O_RDONLY);
    check(!fstat(same, &info) && !stat("/system/bin/bash", &other) && info.st_ino == other.st_ino &&
              !stat("/system/bin/busybox", &other) && info.st_ino != other.st_ino, "numbers of files");
    close(same);
    same = open("/dev/null", O_RDONLY);
    check(!fstat(same, &info) && !stat("/dev/null", &other) && info.st_ino == other.st_ino, "number of a device");
    close(same);
    pid_t me = getpid(), child = fork();
    if (child == 0) _exit(getppid() == me ? 7 : 8);
    check(waitpid(child, &status, 0) == child && WEXITSTATUS(status) == 7, "getppid");
    /* Nothing comes from the terminal, so this takes its time instead of looking again and again. */
    clock_t busy = clock();
    struct pollfd key = {0, POLLIN, 0};
    int early = isatty(0) && poll(&key, 1, 200) == 0 && clock() - busy < 190000;
    check(!early, "poll of the terminal waits");
    struct dirent **list = NULL;
    int count = scandir("/system", &list, NULL, alphasort), sorted = count > 2;
    for (int i = 0; i < count; i++) {
        if (i + 1 < count && strcmp(list[i]->d_name, list[i + 1]->d_name) > 0) sorted = 0;
        free(list[i]);
    }
    free(list);
    check(sorted, "scandir in order");
    memset(text, 1, sizeof text);
    int fd = open("/dev/zero", O_RDWR);
    check(read(fd, text, sizeof text) == sizeof text && !text[0] && !text[63] && write(fd, text, 9) == 9, "/dev/zero");
    close(fd);
    check(fsync(fd) == -1 && errno == EBADF, "fsync of a closed file");
}

static int compare_numbers(const void *a, const void *b) {
    return (*(const int *)a > *(const int *)b) - (*(const int *)a < *(const int *)b);
}

static int walked, in_order;
static void visit_number(const void *node, VISIT order, int depth) {
    (void)depth;
    if (order != postorder && order != leaf) return;
    in_order &= **(const int *const *)node == walked;
    walked += 2;
}

/* What `htop` and other programs that look at programs use. */
static void processes(void) {
    char name[32] = "", state = 0, text[128] = "";
    int pid = 0, parent = 0;
    FILE *file = fopen("/proc/self/stat", "r");
    int found = file ? fscanf(file, "%d (%31[^)]) %c %d", &pid, name, &state, &parent) : 0;
    if (file) fclose(file);
    check(found == 4 && pid == getpid() && parent == getppid() && state == 'R', "/proc/self/stat");
    pid_t sleeper = fork();
    if (sleeper == 0) {
        sleep(20);
        _exit(0);
    }
    usleep(100000);
    snprintf(text, sizeof text, "/proc/%d/stat", sleeper);
    file = fopen(text, "r");
    found = file ? fscanf(file, "%d (%*[^)]) %c %d", &pid, &state, &parent) : 0;
    if (file) fclose(file);
    check(found == 3 && pid == sleeper && parent == getpid() && state == 'S', "stat of a sleeping program");
    kill(sleeper, SIGSTOP);
    usleep(50000);
    file = fopen(text, "r");
    found = file ? fscanf(file, "%*d (%*[^)]) %c", &state) : 0;
    if (file) fclose(file);
    check(found == 1 && state == 'T', "stat of a stopped program");
    kill(sleeper, SIGKILL);
    waitpid(sleeper, NULL, 0);
    struct stat info;
    check(stat(text, &info) == -1 && errno == ENOENT, "no folder of a program that ended");
    struct passwd *owner = !stat("/proc/self", &info) && S_ISDIR(info.st_mode) ? getpwuid(info.st_uid) : NULL;
    check(owner && owner->pw_uid == info.st_uid && owner->pw_name[0], "owner of a program");
    int fd = open("/proc/self/cmdline", O_RDONLY);
    ssize_t len = read(fd, text, sizeof text);
    close(fd);
    check(len > 0 && !text[len - 1] && strstr(text, "PosixTest"), "/proc/self/cmdline");
    /* 1 is init, a program of the system. */
    fd = open("/proc/1/environ", O_RDONLY);
    check(info.st_uid == 0 || (fd == -1 && errno == EACCES), "variables of others are secret");
    if (fd >= 0) close(fd);
    unsigned long total = 0, left = 0;
    double load[3] = {-1, -1, -1};
    file = fopen("/proc/meminfo", "r");
    found = file ? fscanf(file, "MemTotal: %lu kB MemFree: %lu kB", &total, &left) : 0;
    if (file) fclose(file);
    file = fopen("/proc/loadavg", "r");
    found += file ? fscanf(file, "%lf %lf %lf", &load[0], &load[1], &load[2]) : 0;
    if (file) fclose(file);
    check(found == 5 && left > 1000 && left < total && load[0] >= 0 && load[2] >= 0 && load[2] < 64, "/proc about the computer");
    struct utsname about;
    check(!uname(&about) && strchr(about.release, '.') && !strchr(about.release, '\n'), "uname gives the version");
    static int numbers[200];
    void *root = NULL;
    for (int i = 0; i < 200; i++) numbers[i] = i, tsearch(&numbers[i], &root, compare_numbers);
    for (int i = 0; i < 200; i += 2) tdelete(&numbers[i], &root, compare_numbers);
    walked = 1, in_order = 1;
    twalk(root, visit_number);
    check(in_order && walked == 201 && tfind(&numbers[7], &root, compare_numbers) &&
              !tfind(&numbers[8], &root, compare_numbers), "tsearch, tfind, tdelete, twalk");
    while (root) tdelete(*(int **)root, &root, compare_numbers);
    check(wcwidth(L'a') == 1 && wcwidth(0x4E2D) == 2 && wcwidth(0x301) == 0 && wcwidth(7) == -1 &&
              wcswidth(L"za\x017C\x00F3\x0142\x0107", 9) == 6, "wcwidth");
    wchar_t wide[16];
    char narrow[16];
    mbstate_t part = {0};
    size_t count = mbstowcs(wide, "\u017C\u251C\U0001F600a", 16);
    check(count == 4 && wide[0] == 0x17C && wide[1] == 0x251C && wide[2] == 0x1F600 && wide[3] == 'a' &&
              wcstombs(narrow, wide, 16) == 10 && !strcmp(narrow, "\u017C\u251C\U0001F600a") &&
              wcstombs(narrow, wide, 4) == 2 && mblen("\xC0\x80", 2) == -1 && mblen("\xED\xA0\x80", 3) == -1 &&
              mbrtowc(wide, "\xE2", 1, &part) == (size_t)-2 &&
              mbrtowc(wide, "\x94\x9C", 2, &part) == 2 && wide[0] == 0x251C && mbsinit(&part), "UTF-8");
    check(iswprint(0x251C) && !iswalpha(0x251C) && iswalpha(0x142) && towupper(0x142) == 0x141 &&
              towlower(0x17B) == 0x17C && towupper(0x436) == 0x416 && iswupper(0x104) && !iswprint(0x85) &&
              towupper(0xDF) == 0xDF && towupper(0x101) == 0x100, "wctype");
}

/* What the X server and its programs need: /tmp, the shell of Linux, the account, waiting bytes. */
static void for_x11(void) {
    unlink("/tmp/posix-test");
    int fd = open("/tmp/posix-test", O_RDWR | O_CREAT | O_EXCL, 0600);
    check(fd >= 0 && write(fd, "tmp", 3) == 3, "a file in /tmp");
    if (fd >= 0) close(fd);
    struct stat info;
    check(stat("/tmp/posix-test", &info) == 0 && info.st_size == 3, "stat of a file in /tmp");
    check(unlink("/tmp/posix-test") == 0 && stat("/tmp/posix-test", &info) == -1, "unlink in /tmp");

    int out[2];
    char text[64];
    check(pipe2(out, O_CLOEXEC) == 0, "pipe for the shell");
    pid_t pid = fork();
    if (pid == 0) {
        dup2(out[1], 1);
        execl("/bin/sh", "sh", "-c", "echo $((40 + 2))", (char *)NULL);
        _exit(127);
    }
    close(out[1]);
    /* The shell may write the line in parts. */
    ssize_t got, total = 0;
    while ((got = read(out[0], text + total, sizeof text - 1 - (size_t)total)) > 0) total += got;
    text[total] = 0;
    close(out[0]);
    check(ended_well(pid) && !strcmp(text, "42\n"), "/bin/sh is the shell");

    struct passwd user, *found = NULL;
    char names[256];
    check(getpwuid_r(getuid(), &user, names, sizeof names, &found) == 0 && found == &user &&
          user.pw_name >= names && user.pw_name < names + sizeof names, "getpwuid_r");
    check(getpwuid_r(getuid(), &user, names, 2, &found) == ERANGE && !found, "getpwuid_r without room");
    check(setuid(getuid()) == 0 && setgid(getgid()) == 0, "setuid to the same account");

    int ends[2], waiting = -1, on = 1;
    check(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, ends) == 0, "socketpair");
    check(ioctl(ends[0], FIONREAD, &waiting) == 0 && waiting == 0, "FIONREAD without bytes");
    check(write(ends[1], "12345", 5) == 5 && ioctl(ends[0], FIONREAD, &waiting) == 0 && waiting == 5,
          "FIONREAD with five bytes");
    check(read(ends[0], text, sizeof text) == 5, "the bytes are still there");
    check(ioctl(ends[0], FIONBIO, &on) == 0 && read(ends[0], text, 1) == -1 && errno == EAGAIN, "FIONBIO");
    close(ends[0]);
    close(ends[1]);

    check(remainder(5, 3) == -1 && remainder(-5, 3) == 1 && remainder(3, 2) == -1 && remainder(5, 2) == 1,
          "remainder");
    check(!strcmp(strerror(EMSGSIZE), "Message too long"), "text of a socket error");
}

/* Whether `count` bytes from `place` on are what large_files wrote there. */
static int is_pattern(int fd, off_t place, size_t count) {
    static unsigned char data[70000];
    if (pread(fd, data, count, place) != (ssize_t)count) return 0;
    for (size_t i = 0; i < count; i++) {
        if (data[i] != (unsigned char)((place + i) * 7 + (place + i) / 1000)) return 0;
    }
    return 1;
}

static int write_pattern(int fd, off_t place, size_t count) {
    static unsigned char data[70000];
    for (size_t i = 0; i < count; i++) data[i] = (place + i) * 7 + (place + i) / 1000;
    return write(fd, data, count) == (ssize_t)count;
}

/* Files of more than 1 MiB stay on the disk while they are written. */
static void large_files(void) {
    static const char name[] = "/user/large.tmp", other[] = "/user/large2.tmp";
    const off_t size = 50 * 70000;
    struct stat info;
    char data[1000];
    int fd = open(name, O_RDWR | O_CREAT | O_TRUNC, 0644), good = fd >= 0;
    for (off_t at = 0; at < size; at += 70000) good &= write_pattern(fd, at, 70000);
    check(good && !fstat(fd, &info) && info.st_size == size, "a large file is written");
    good = 1;
    for (off_t at = 0; at < size; at += 65000) good &= is_pattern(fd, at, at + 65000 > size ? size - at : 65000);
    check(good && is_pattern(fd, size - 10, 10) && pread(fd, data, 10, size) == 0, "a large file is read while open");
    good = lseek(fd, 0, SEEK_SET) == 0;
    for (int i = 0; i < 3500; i++) good &= read(fd, data, sizeof data) == sizeof data;
    check(good && read(fd, data, sizeof data) == 0, "reads end only at the end");
    check(pwrite(fd, "changed", 7, 1048573) == 7 && pread(fd, data, 9, 1048572) == 9 && !memcmp(data + 1, "changed", 7) &&
              is_pattern(fd, 1000000, 48573) && is_pattern(fd, 1048580, 60000) && lseek(fd, 0, SEEK_CUR) == size,
          "pwrite inside a large file");
    check(!rename(name, other) && write_pattern(fd, size, 70000) && access(name, 0) && !fsync(fd) &&
              !stat(other, &info) && info.st_size == size + 70000, "a large file is renamed while open");
    check(!unlink(other) && access(other, 0) && write_pattern(fd, size + 70000, 70000) &&
              is_pattern(fd, size + 60000, 70000) && !ftruncate(fd, 2000001) && !fstat(fd, &info) &&
              info.st_size == 2000001 && is_pattern(fd, 1990001, 10000), "a large file is used after unlink");
    check(lseek(fd, 3000000, SEEK_SET) == 3000000 && write(fd, "end", 3) == 3 && pread(fd, data, 1000, 2000001) == 1000 &&
              !data[0] && !data[999] && pread(fd, data, 9, 2999999) == 4 && !data[0] && !memcmp(data + 1, "end", 3),
          "a hole in a large file");
    check(!close(fd) && access(other, 0) && access(name, 0), "nothing is left of it");

    fd = open(name, O_WRONLY | O_CREAT | O_APPEND, 0644), good = 1;
    for (off_t at = 0; at < 1400000; at += 70000) good &= write_pattern(fd, at, 70000);
    pid_t child = fork();
    if (child == 0) _exit(!write_pattern(fd, 1400000, 30000));
    int status = 1;
    good &= waitpid(child, &status, 0) == child && status == 0 && write_pattern(fd, 1430000, 500) && !close(fd);
    fd = open(name, O_RDWR | O_APPEND);
    good &= write_pattern(fd, 1430500, 500) && !fstat(fd, &info) && info.st_size == 1431000;
    for (off_t at = 0; at < 1431000; at += 53000) good &= is_pattern(fd, at, 53000);
    check(good && !close(fd), "two programs append to a large file");
    unlink(name);
}

/* How many bytes the pipe `fd` has now, without waiting for more. */
static int waits_in(int fd) {
    struct pollfd entry = {fd, POLLIN, 0};
    return poll(&entry, 1, 0) == 1 && entry.revents & POLLIN;
}

/* Two programs write lines of `size` bytes to one pipe, and none may be torn. */
static int whole_lines(size_t size) {
    int ends[2], good = 1, count = 0;
    if (pipe(ends)) return 0;
    char line[4096];
    for (int who = 0; who < 2; who++) {
        if (fork()) continue;
        memset(line, 'a' + who, size);
        for (int i = 0; i < 60; i++) write(ends[1], line, size);
        _exit(0);
    }
    close(ends[1]);
    FILE *file = fdopen(ends[0], "r");
    while (file && fread(line, 1, size, file) == size) {
        for (size_t i = 1; i < size; i++) good &= line[i] == line[0];
        count++;
    }
    if (file) fclose(file);
    while (wait(NULL) > 0) {}
    return good && count == 120;
}

static void *many_lines(void *arg) {
    FILE *file = arg;
    for (int i = 0; i < 400; i++) fprintf(file, "%s-%d-%s\n", "begin", i % 10, "end");
    return NULL;
}

/* Pipes that move much at once, and the buffers of FILE. */
static void streams(void) {
    static unsigned char much[300000], back[4096];
    int ends[2], status = 0;
    for (size_t i = 0; i < sizeof much; i++) much[i] = (unsigned char)(i * 7 + (i >> 8) * 3);

    check(!pipe2(ends, O_CLOEXEC), "a pipe");
    fflush(stdout);
    pid_t pid = fork();
    if (pid == 0) {
        close(ends[0]);
        _exit(write(ends[1], much, sizeof much) == (ssize_t)sizeof much ? 0 : 1);
    }
    close(ends[1]);
    size_t place = 0, most = 0;
    int same = 1;
    static unsigned char large[65536];
    for (ssize_t got; (got = read(ends[0], large, sizeof large)) > 0; place += (size_t)got) {
        if ((size_t)got > most) most = (size_t)got;
        same &= place + (size_t)got <= sizeof much && !memcmp(large, much + place, (size_t)got);
    }
    waitpid(pid, &status, 0);
    check(same && place == sizeof much && WEXITSTATUS(status) == 0, "much through a pipe");
    check(most > 4096, "many bytes at once");
    close(ends[0]);

    pipe2(ends, O_CLOEXEC | O_NONBLOCK);
    ssize_t first = write(ends[1], much, sizeof much), second = write(ends[1], much, 1);
    check(first == 65536 && second == -1 && errno == EAGAIN, "a full pipe");
    struct pollfd entry = {ends[1], POLLOUT, 0};
    int before = poll(&entry, 1, 0);
    read(ends[0], back, 4000);
    int between = poll(&entry, 1, 0);
    ssize_t part = write(ends[1], much, 4096);
    int torn = part != -1 || errno != EAGAIN;
    read(ends[0], back, 96);
    int after = poll(&entry, 1, 0);
    check(before == 0 && between == 0 && !torn && after == 1 && write(ends[1], much, 4096) == 4096,
          "4096 bytes go in together");
    close(ends[0]);
    fflush(stdout);
    pid = fork();
    if (pid == 0) _exit(write(ends[1], much, 1) == 1);
    waitpid(pid, &status, 0);
    signal(SIGPIPE, SIG_IGN);
    check(WIFSIGNALED(status) && WTERMSIG(status) == SIGPIPE && write(ends[1], much, 5000) == -1 && errno == EPIPE,
          "a pipe that nobody reads");
    signal(SIGPIPE, SIG_DFL);
    close(ends[1]);
    char name[32];
    struct stat about;
    pipe(ends);
    snprintf(name, sizeof name, "/dev/fd/%d", ends[0]);
    int again = open(name, O_RDONLY);
    write(ends[1], "named", 5);
    check(!stat(name, &about) && S_ISFIFO(about.st_mode) && !access(name, F_OK) && read(again, back, 10) == 5 &&
              open("/dev/fd/99", O_RDONLY) == -1, "/dev/fd");
    close(again), close(ends[0]), close(ends[1]);
    check(whole_lines(100) && whole_lines(4096), "two writers do not mix");

    /* A signal ends a write after a part, and the pipe goes on working. */
    pipe2(ends, O_CLOEXEC);
    struct sigaction action, old;
    memset(&action, 0, sizeof action);
    action.sa_handler = on_signal;
    sigaction(SIGALRM, &action, &old);
    struct itimerval soon = {{0, 0}, {0, 100000}};
    setitimer(ITIMER_REAL, &soon, NULL);
    ssize_t some = write(ends[1], much, sizeof much);
    same = 1, place = 0;
    while (waits_in(ends[0])) {
        ssize_t got = read(ends[0], large, 5000);
        if (got <= 0) break;
        same &= !memcmp(large, much + place, (size_t)got);
        place += (size_t)got;
    }
    check(some == 65536 && place == 65536 && same, "a write that a signal ends");
    setitimer(ITIMER_REAL, &soon, NULL);
    ssize_t none = read(ends[0], large, 5000);
    int error = errno;
    write(ends[1], much, 5000);
    check(none == -1 && error == EINTR && read(ends[0], large, 5000) == 5000 && !memcmp(large, much, 5000),
          "a read that a signal ends");
    sigaction(SIGALRM, &old, NULL);

    /* Text waits in the buffer until it is needed. */
    FILE *out = fdopen(ends[1], "w"), *in = fdopen(ends[0], "r");
    fprintf(out, "%s %d\n", "line", 1);
    int early = waits_in(ends[0]);
    fflush(out);
    int late = waits_in(ends[0]);
    char text[64] = "";
    check(!early && late && fgets(text, sizeof text, in) && !strcmp(text, "line 1\n"), "fflush of a pipe");
    setvbuf(out, NULL, _IOLBF, 0);
    fputs("a", out);
    early = waits_in(ends[0]);
    fputs("b\nc", out);
    late = waits_in(ends[0]);
    setvbuf(out, NULL, _IONBF, 0);
    check(!early && late && fgetc(in) == 'a' && fgetc(in) == 'b' && fgetc(in) == '\n' && fgetc(in) == 'c',
          "setvbuf");
    fclose(out);
    check(fgetc(in) == EOF && feof(in) && !ferror(in) && ungetc('x', in) == 'x' && !feof(in) && fgetc(in) == 'x' &&
              fgetc(in) == EOF, "the end of a pipe");
    fclose(in);

    /* exit writes what waits, _exit does not. */
    for (int how = 0; how < 2; how++) {
        pipe2(ends, O_CLOEXEC);
        fflush(stdout);
        pid = fork();
        if (pid == 0) {
            FILE *file = fdopen(ends[1], "w");
            fputs("last words", file);
            if (how) _exit(0);
            exit(0);
        }
        close(ends[1]);
        waitpid(pid, &status, 0);
        ssize_t got = read(ends[0], text, sizeof text);
        check(how ? got == 0 : got == 10 && !memcmp(text, "last words", 10), how ? "_exit forgets" : "exit writes");
        close(ends[0]);
    }

    /* Files: places, both directions, and what another program has read. */
    FILE *file = fopen("/user/stream.tmp", "w+");
    for (int i = 0; i < 2000; i++) fprintf(file, "line %d\n", i);
    long end = ftell(file);
    check(end == 18890 && !fseek(file, 0, SEEK_SET) && fgets(text, sizeof text, file) &&
              !strcmp(text, "line 0\n") && ftell(file) == 7, "ftell");
    fgetc(file);
    ungetc('L', file);
    check(ftell(file) == 7 && fgetc(file) == 'L' && !fseek(file, 5, SEEK_CUR) && ftell(file) == 13 &&
              fgetc(file) == '\n' && fgetc(file) == 'l', "fseek from here");
    fseek(file, 7, SEEK_SET);
    fgetc(file);
    fseek(file, 0, SEEK_CUR);
    fputs("IN", file);
    fseek(file, 0, SEEK_CUR);
    check(fgetc(file) == 'e' && !fseek(file, 7, SEEK_SET) && fgets(text, sizeof text, file) &&
              !strcmp(text, "lINe 1\n"), "reading and writing one file");
    char *line = NULL;
    size_t room = 0;
    int lines = 2;
    rewind(file);
    fgets(text, sizeof text, file), fgets(text, sizeof text, file);
    for (int wanted; getline(&line, &room, file) > 0; lines++) lines -= sscanf(line, "line %d", &wanted) != 1 || wanted != lines;
    check(lines == 2000 && feof(file), "getline");
    free(line);
    fclose(file);
    int shared = open("/user/stream.tmp", O_RDONLY);
    fflush(stdout);
    pid = fork();
    if (pid == 0) {
        file = fdopen(shared, "r");
        fgets(text, sizeof text, file);
        exit(0);
    }
    waitpid(pid, &status, 0);
    check(read(shared, text, 6) == 6 && !memcmp(text, "lINe 1", 6), "the next program goes on after the line");
    close(shared);

    /* One FILE of several threads. */
    pthread_t threads[3];
    file = fopen("/user/stream.tmp", "w");
    for (int i = 0; i < 3; i++) pthread_create(&threads[i], NULL, many_lines, file);
    for (int i = 0; i < 3; i++) pthread_join(threads[i], NULL);
    fclose(file);
    file = fopen("/user/stream.tmp", "r");
    int number;
    for (lines = 0; fgets(text, sizeof text, file); lines++) {
        char rest[8] = "";
        if (strlen(text) != 12 || sscanf(text, "begin-%d-%3s", &number, rest) != 2 || strcmp(rest, "end")) lines = -10000;
    }
    fclose(file);
    unlink("/user/stream.tmp");
    check(lines == 1200, "threads write whole lines");
    check(freopen("/dev/full.none", "r", stdin) == NULL && fopen("/user/none.tmp", "r") == NULL, "files that are not there");
}

/* Semaphores and messages of System V. */
static void sysv_messages(void) {
    int id = semget(IPC_PRIVATE, 2, IPC_CREAT | 0600), queue = msgget(IPC_PRIVATE, IPC_CREAT | 0600);
    check(id >= 0 && queue >= 0, "semget and msgget");
    struct sembuf take = {1, -1, 0}, give = {1, 1, 0}, zero[2] = {{0, 0, 0}, {0, 1, SEM_UNDO}};
    struct {
        long type;
        char text[300];
    } message = {7, "from the child"}, got = {0};
    pid_t pid = fork();
    if (!pid) {
        if (semop(id, zero, 2) || msgsnd(queue, &message, sizeof message.text, 0)) _exit(1);
        _exit(semop(id, &give, 1));
    }
    struct timespec limit = {5, 0};
    check(!semtimedop(id, &take, 1, &limit), "semtimedop");
    check(msgrcv(queue, &got, sizeof got.text, 7, 0) == 300 && !strcmp(got.text, message.text),
          "msgrcv");
    int status = -1;
    waitpid(pid, &status, 0);
    check(!status && semctl(id, 0, GETVAL) == 0 && semctl(id, 1, GETPID) == getpid(), "SEM_UNDO");
    check(!semctl(id, 1, SETVAL, 40000) == 0 && errno == ERANGE, "SETVAL of too much");
    limit = (struct timespec){0, 20000000};
    check(semtimedop(id, &take, 1, &limit) == -1 && errno == EAGAIN, "semtimedop in vain");
    struct semid_ds about;
    struct msqid_ds queued;
    check(!semctl(id, 0, IPC_STAT, &about) && about.sem_nsems == 2, "IPC_STAT of semaphores");
    check(!msgctl(queue, IPC_STAT, &queued) && queued.msg_qnum == 0 && queued.msg_lspid == pid,
          "IPC_STAT of messages");
    check(!semctl(id, 0, IPC_RMID) && !msgctl(queue, IPC_RMID, NULL), "IPC_RMID");
    check(semop(id, &give, 1) == -1 && errno == EINVAL, "semop after IPC_RMID");
}

/* Changes of files that another program makes, and memory of System V between two programs. */
static void other_programs(void) {
    const char *folder = "/tmp/posix-watched", *name = "/tmp/posix-watched/file";
    union {
        struct inotify_event event;
        char bytes[512];
    } got;
    unlink(name);
    rmdir(folder);
    mkdir(folder, 0700);
    int fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    int watch = inotify_add_watch(fd, folder, IN_CREATE | IN_CLOSE_WRITE | IN_DELETE);
    check(fd >= 0 && watch > 0, "inotify_add_watch");
    int id = shmget(IPC_PRIVATE, 6000, IPC_CREAT | 0600);
    volatile int *shared = shmat(id, NULL, 0);
    check(id >= 0 && shared != (void *)-1 && !shared[1499], "shmget and shmat");
    if (fd < 0 || shared == (void *)-1) return;
    pid_t pid = fork();
    if (!pid) {
        int file = open(name, O_CREAT | O_WRONLY, 0600);
        write(file, "x", 1);
        close(file);
        shared[1499] = 77;
        _exit(unlink(name));
    }
    struct pollfd wait = {fd, POLLIN, 0};
    check(poll(&wait, 1, 3000) == 1, "poll of inotify");
    int status = -1, bytes = 0;
    waitpid(pid, &status, 0);
    check(status == 0 && shared[1499] == 77, "memory that another program wrote");
    check(!ioctl(fd, FIONREAD, &bytes) && bytes == 96, "FIONREAD of inotify");
    ssize_t count = read(fd, &got, sizeof got);
    check(count == 96 && got.event.mask == IN_CREATE && !strcmp(got.event.name, "file"),
          "events of another program");
    check(read(fd, &got, sizeof got) == -1 && errno == EAGAIN, "no more events");
    struct shmid_ds about;
    check(!shmctl(id, IPC_STAT, &about) && about.shm_segsz == 6000 && about.shm_nattch == 1 &&
              about.shm_cpid == getpid(),
          "shmctl");
    check(!shmctl(id, IPC_RMID, NULL) && !shmdt((void *)shared), "end of shared memory");
    close(fd);
    rmdir(folder);
}

/* Pictures between parts of changing size, as the server of X takes them: free blocks that lie behind
 * each other have to become one again, or every picture needs new memory. */
static void joined_blocks(void) {
    uintptr_t least = UINTPTR_MAX, most = 0;
    int all = 1;
    for (int i = 0; i < 400; i++) {
        char *part = malloc(90000 + i * 7919 % 170000), *picture = malloc(360000);
        all &= part && picture;
        if (picture) picture[0] = picture[359999] = 1;
        if ((uintptr_t)picture < least) least = (uintptr_t)picture;
        if ((uintptr_t)picture > most) most = (uintptr_t)picture;
        free(part);
        free(picture);
    }
    check(all && most - least < 16 << 20, "malloc joins free blocks");
}

/* Shared memory that comes and goes at one address while a thread on another CPU reads there. */
static struct {
    volatile int *place;
    int turn, answered, seen;
} remap;

static void *remap_reader(void *unused) {
    (void)unused;
    int alone = sysconf(_SC_NPROCESSORS_ONLN) == 1;
    for (int turn = 1;; turn++) {
        /* Without sleeping, so that the thread stays on its CPU. If that is the only one, the other
         * thread needs it too. */
        while (__atomic_load_n(&remap.turn, __ATOMIC_ACQUIRE) < turn) {
            if (alone) sched_yield();
            else __asm__ volatile("pause");
        }
        if (!remap.place) return NULL;
        remap.seen = *remap.place;
        __atomic_store_n(&remap.answered, turn, __ATOMIC_RELEASE);
    }
}

static void remapped(void) {
    enum { TURNS = 300 };
    pthread_t reader;
    int turn = 0, wrong = 0, same = 0;
    volatile int *before = NULL;
    check(pthread_create(&reader, NULL, remap_reader, NULL) == 0, "a thread that reads");
    while (turn < TURNS) {
        /* It gets its memory while the one before still has some, so that is not the same. */
        int fd = memfd_create("remap", 0), number = turn + 1;
        if (fd < 0 || write(fd, &number, sizeof number) != sizeof number) break;
        if (before) munmap((void *)before, 4096);
        int *place = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        close(fd);
        if (place == MAP_FAILED) break;
        same += place == before;
        before = remap.place = place;
        __atomic_store_n(&remap.turn, ++turn, __ATOMIC_RELEASE);
        while (__atomic_load_n(&remap.answered, __ATOMIC_ACQUIRE) < turn) sched_yield();
        wrong += remap.seen != turn;
    }
    remap.place = NULL;
    __atomic_store_n(&remap.turn, turn + 1, __ATOMIC_RELEASE);
    pthread_join(reader, NULL);
    if (before) munmap((void *)before, 4096);
    if (wrong) printf("%d of %d were old, %d at the same address\n", wrong, TURNS, same);
    check(turn == TURNS && same > TURNS / 2, "shared memory at the address of the one before");
    check(wrong == 0, "a thread on another CPU sees the new memory");
}

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "remap")) {
        remapped();
        printf(failures ? "REMAP FAILED (%d)\n" : "REMAP OK\n", failures);
        return failures != 0;
    }
    if (argc > 1 && !strcmp(argv[1], "terminal")) return on_terminal();
    if (argc > 1 && !strcmp(argv[1], "child")) return child(argc, argv);
    if (argc > 2 && !strcmp(argv[1], "exec")) return replaced(argv);
    if (argc > 2 && !strcmp(argv[1], "say")) return say(argc, argv);
    if (argc > 1 && !strcmp(argv[1], "copy")) return copy();
    if (argc > 2 && !strcmp(argv[1], "arguments")) return arguments_came(argc, argv);
    if (argc > 1 && !strcmp(argv[1], "time")) {
        struct timespec now;
        clock_gettime(CLOCK_REALTIME, &now);
        long time = now.tv_sec * 1000L + now.tv_nsec / 1000000;
        return write(1, &time, sizeof time) != sizeof time;
    }
    if (argc > 1 && !strcmp(argv[1], "files")) {
        large_files();
        return failures != 0;
    }
    if (argc > 1 && !strcmp(argv[1], "streams")) {
        streams();
        arguments();
        clocks();
        printf(failures ? "STREAMS FAILED (%d)\n" : "STREAMS OK\n", failures);
        return failures != 0;
    }
    /* Only the parts for programs with a display server, for work on them. */
    if (argc > 1 && !strcmp(argv[1], "server")) {
        memory_files();
        local_sockets();
        shared_memory();
        events();
        other_programs();
        sysv_messages();
        killed_programs();
        pseudoterminals();
        processes();
        for_x11();
        printf(failures ? "POSIX FAILED (%d)\n" : "SERVER PARTS OK\n", failures);
        return failures != 0;
    }
    printf("POSIX test, %d argument(s):", argc);
    for (int i = 0; i < argc; i++) printf(" [%s]", argv[i]);
    printf("\n");
    check(console_refused(), "no right of the kernel console");

    /* A program on the other ends of two pipes. */
    setenv("TEST_VAR", "inherited", 1);
    check(chdir("/system") == 0, "chdir /system");
    int in[2], out[2];
    check(pipe2(in, O_CLOEXEC) == 0 && pipe2(out, O_CLOEXEC) == 0, "pipes");
    posix_spawn_file_actions_t actions;
    posix_spawn_file_actions_init(&actions);
    posix_spawn_file_actions_adddup2(&actions, in[0], 0);
    posix_spawn_file_actions_adddup2(&actions, out[1], 1);
    char *child_argv[] = {"PosixTest", "child", "two words", NULL};
    pid_t pid = -1;
    int started = posix_spawn(&pid, SELF, &actions, NULL, child_argv, environ);
    check(started == 0 && pid > 0, "posix_spawn with pipes");
    posix_spawn_file_actions_destroy(&actions);
    close(in[0]);
    close(out[1]);
    const char *message = "through a pipe\n";
    check(write(in[1], message, strlen(message)) == (ssize_t)strlen(message), "write to pipe");
    close(in[1]);
    char answer[512];
    ssize_t got, total = 0;
    while ((got = read(out[0], answer + total, sizeof answer - 1 - (size_t)total)) > 0) total += got;
    answer[total] = 0;
    close(out[0]);
    printf("%s", answer);
    check(strstr(answer, "child: two words, TEST_VAR=inherited, folder /system") != NULL,
          "arguments, environment and folder");
    check(strstr(answer, "child read: THROUGH A PIPE") != NULL, "pipe to the child and back");
    int status = 0;
    check(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 7,
          "waitpid gives exit code 7");
    check(waitpid(-1, &status, WNOHANG) == -1 && errno == ECHILD, "no more children");

    /* Output of a program into a file, by a relative path. */
    check(chdir("/user") == 0, "chdir /user");
    posix_spawn_file_actions_init(&actions);
    posix_spawn_file_actions_addopen(&actions, 0, "/system/apps/Hello.hsapp/exec", O_RDONLY, 0);
    posix_spawn_file_actions_addopen(&actions, 1, "posix-out.txt", O_WRONLY | O_CREAT | O_TRUNC,
                                     0644);
    char *quiet_argv[] = {"PosixTest", "child", "to a file", NULL};
    check(posix_spawn(&pid, SELF, &actions, NULL, quiet_argv, NULL) == 0, "posix_spawn into file");
    posix_spawn_file_actions_destroy(&actions);
    waitpid(pid, &status, 0);
    FILE *file = fopen("posix-out.txt", "r");
    char line[128] = "";
    if (file) {
        fgets(line, sizeof line, file);
        fclose(file);
    }
    check(!strncmp(line, "child: to a file", 16), "output redirected to /user/posix-out.txt");

    /* Folders and files. */
    DIR *dir = opendir("/system/apps");
    int entries = 0, found = 0;
    struct dirent *entry;
    while (dir && (entry = readdir(dir))) {
        entries++;
        if (!strcmp(entry->d_name, "PosixTest.hsapp") && entry->d_type == DT_DIR) found = 1;
    }
    if (dir) closedir(dir);
    printf("%d entries in /system/apps\n", entries);
    check(found, "opendir and readdir");
    struct stat info;
    check(stat("posix-out.txt", &info) == 0 && S_ISREG(info.st_mode) && info.st_size > 16,
          "stat of a file");
    check(stat("/system", &info) == 0 && S_ISDIR(info.st_mode), "stat of a folder");
    check(stat("/no/such/file", &info) == -1 && errno == ENOENT, "stat of nothing");
    int fd = open("posix-out.txt", O_RDONLY);
    int copy = dup(fd);
    char first[6] = "";
    check(fd >= 0 && copy > fd && read(copy, first, 5) == 5 && !strcmp(first, "child"), "dup");
    close(fd);
    close(copy);
    check(unlink("posix-out.txt") == 0 && access("posix-out.txt", F_OK) == -1, "unlink");

    /* Time and signals. */
    time_t now = time(NULL);
    char date[32];
    strftime(date, sizeof date, "%Y-%m-%d %H:%M:%S", localtime(&now));
    printf("Now: %s\n", date);
    check(now > 1700000000 || now < 100000, "time");
    signal(SIGUSR1, on_signal);
    raise(SIGUSR1);
    check(caught == SIGUSR1, "signal handler");
    check(isatty(1) && !isatty(in[0]), "isatty");

    /* fork: a copy with its own memory and the same descriptors. */
    int ends[2];
    pipe(ends);
    pid_t twin = fork();
    if (twin == 0) {
        copied = 2;
        close(ends[0]);
        write(ends[1], "from the copy", 13);
        _exit(copied + 3);
    }
    close(ends[1]);
    char heard[32] = "";
    ssize_t part, heard_len = 0;
    while ((part = read(ends[0], heard + heard_len, sizeof heard - 1 - (size_t)heard_len)) > 0)
        heard_len += part;
    close(ends[0]);
    waitpid(twin, &status, 0);
    check(twin > 0 && !strcmp(heard, "from the copy") && WEXITSTATUS(status) == 5 && copied == 1,
          "fork with a pipe");

    /* Both use the same pages until one of them writes, or the system does it for them. */
    size_t many = 300, page = 4096;
    char *shared_pages = malloc(many * page);
    memset(shared_pages, 'a', many * page);
    int back[2], forth[2];
    pipe(back), pipe(forth);
    pid_t other = fork();
    if (other == 0) {
        char go;
        read(forth[0], &go, 1);
        int same = shared_pages[7 * page] == 'a' && shared_pages[9 * page] == 'a';
        for (size_t i = 0; i < many; i += 2) shared_pages[i * page] = 'c';
        pid_t third = fork();
        if (third == 0) _exit(shared_pages[2 * page] == 'c' && shared_pages[3 * page] == 'a' ? 0 : 1);
        int result = 1;
        waitpid(third, &result, 0);
        _exit(same && !result ? 6 : 1);
    }
    shared_pages[7 * page] = 'p';
    write(back[1], "kernel", 6);
    read(back[0], shared_pages + 9 * page, 6);
    write(forth[1], "g", 1);
    waitpid(other, &status, 0);
    int good = shared_pages[7 * page] == 'p' && !memcmp(shared_pages + 9 * page, "kernel", 6);
    for (size_t i = 0; i < many; i += 2) good &= shared_pages[i * page] == 'a';
    check(other > 0 && WEXITSTATUS(status) == 6 && good, "pages after fork");
    for (int i = 0; i < 2; i++) close(back[i]), close(forth[i]);
    free(shared_pages);

    /* exec: the copy becomes another program with the same process id. */
    pid_t again = fork();
    if (again == 0) {
        char me[16];
        snprintf(me, sizeof me, "%d", getpid());
        execl(SELF, "PosixTest", "exec", me, (char *)NULL);
        _exit(99);
    }
    waitpid(again, &status, 0);
    check(again > 0 && WEXITSTATUS(status) == 9, "fork and execl");
    redirections();

    /* Signals between programs: a handler in another process, blocking, groups, stop and
     * continue, and the end of a program by a signal. */
    signal(SIGCHLD, on_signal);
    caught = 0;
    sigset_t block, old;
    sigemptyset(&block);
    sigaddset(&block, SIGUSR2);
    sigprocmask(SIG_BLOCK, &block, &old);
    signal(SIGUSR2, on_signal);
    raise(SIGUSR2);
    int blocked = caught == 0;
    sigprocmask(SIG_SETMASK, &old, NULL);
    check(blocked && caught == SIGUSR2, "sigprocmask holds a signal until unblocked");

    pid_t sleeper = fork();
    if (sleeper == 0) {
        setpgid(0, 0);
        for (;;) pause();
    }
    setpgid(sleeper, sleeper);
    check(getpgid(sleeper) == sleeper && getpgrp() != sleeper, "process groups");
    kill(sleeper, SIGSTOP);
    check(waitpid(sleeper, &status, WUNTRACED) == sleeper && WIFSTOPPED(status) &&
              WSTOPSIG(status) == SIGSTOP,
          "SIGSTOP stops a child");
    kill(sleeper, SIGCONT);
    caught = 0;
    killpg(sleeper, SIGTERM);
    check(waitpid(sleeper, &status, 0) == sleeper && WIFSIGNALED(status) &&
              WTERMSIG(status) == SIGTERM,
          "SIGTERM to a group ends the child");
    check(caught == SIGCHLD, "SIGCHLD");
    int in_time = 0;
    for (int i = 0; i < 50; i++) {
        caught = 0;
        pid_t child = fork();
        if (child == 0) _exit(0);
        in_time += waitpid(child, &status, 0) == child && caught == SIGCHLD;
    }
    check(in_time == 50, "SIGCHLD before waitpid returns");

    pid_t catcher = fork();
    if (catcher == 0) {
        caught = 0;
        signal(SIGUSR1, on_signal);
        while (!caught) pause();
        _exit(caught == SIGUSR1 ? 4 : 5);
    }
    usleep(20000);
    kill(catcher, SIGUSR1);
    check(waitpid(catcher, &status, 0) == catcher && WIFEXITED(status) && WEXITSTATUS(status) == 4,
          "a handler in another program");

    /* The terminal in poll, select and O_NONBLOCK (readline asks this way whether more keys
     * wait). Input is not read: the next command may already be typed. */
    struct timespec before, after;
    clock_gettime(CLOCK_MONOTONIC, &before);
    struct pollfd watch[2] = {{.fd = 0, .events = POLLIN}, {.fd = 1, .events = POLLOUT}};
    int polled = poll(watch, 2, 0);
    fd_set readable;
    FD_ZERO(&readable);
    FD_SET(0, &readable);
    struct timeval none = {0, 0};
    int selected = select(1, &readable, NULL, NULL, &none);
    clock_gettime(CLOCK_MONOTONIC, &after);
    long waited = (after.tv_sec - before.tv_sec) * 1000 + (after.tv_nsec - before.tv_nsec) / 1000000;
    check(polled >= 1 && watch[1].revents == POLLOUT && selected >= 0 && waited < 500,
          "poll and select of the terminal");
    int flags = fcntl(0, F_GETFL);
    check(fcntl(0, F_SETFL, flags | O_NONBLOCK) == 0 && (fcntl(0, F_GETFL) & O_NONBLOCK) &&
              fcntl(0, F_SETFL, flags) == 0 && !(fcntl(0, F_GETFL) & O_NONBLOCK),
          "O_NONBLOCK of the terminal");

    /* SIGALRM: alarm, setitimer, and sleeps that a caught signal ends (wishlist 2). */
    struct timespec start;
    clock_gettime(CLOCK_MONOTONIC, &start);
    signal(SIGALRM, on_alarm);
    rings = 0;
    alarm(1);
    unsigned left = alarm(1);
    while (!rings) pause();
    check(left == 1 && rings == 1 && ms_since(&start) >= 900 && ms_since(&start) < 1500,
          "alarm and pause");
    clock_gettime(CLOCK_MONOTONIC, &start);
    rings = 0;
    ualarm(100000, 0);
    unsigned rest = sleep(3);
    check(rings == 1 && rest >= 2 && ms_since(&start) < 1000, "SIGALRM ends sleep");
    struct itimerval every = {{0, 50000}, {0, 50000}}, seen;
    rings = 0;
    clock_gettime(CLOCK_MONOTONIC, &start);
    setitimer(ITIMER_REAL, &every, NULL);
    while (rings < 4) pause();
    getitimer(ITIMER_REAL, &seen);
    struct itimerval off = {{0, 0}, {0, 0}};
    setitimer(ITIMER_REAL, &off, NULL);
    long took = ms_since(&start);
    usleep(150000);
    check(rings == 4 && took >= 150 && took < 600 && seen.it_interval.tv_usec == 50000,
          "setitimer repeats and stops");
    struct timespec nap = {2, 0}, nap_left = {0, 0};
    ualarm(50000, 0);
    check(nanosleep(&nap, &nap_left) == -1 && errno == EINTR && nap_left.tv_sec >= 1,
          "nanosleep ends with EINTR");
    pid_t timed = fork();
    if (timed == 0) {
        signal(SIGALRM, SIG_DFL);
        ualarm(50000, 0);
        for (;;) pause();
    }
    check(waitpid(timed, &status, 0) == timed && WIFSIGNALED(status) && WTERMSIG(status) == SIGALRM,
          "SIGALRM ends a program without a handler");

    /* mmap (anonymous + file-backed MAP_SHARED via shm_open) and mprotect. */
    char *anon = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    int mmap_ok = anon != MAP_FAILED && anon[0] == 0;
    if (mmap_ok) {
        strcpy(anon, "delta-mmap");
        mmap_ok = strcmp(anon, "delta-mmap") == 0 && mprotect(anon, 4096, PROT_READ) == 0 &&
                  munmap(anon, 4096) == 0;
    }
    check(mmap_ok, "mmap MAP_ANONYMOUS + mprotect + munmap");

    int sfd = shm_open("/posix_shm_test", O_CREAT | O_RDWR | O_TRUNC, 0600);
    int shm_ok = 0;
    if (sfd >= 0) {
        write(sfd, "hello-shm-0000", 14);
        char *sm = mmap(NULL, 14, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
        if (sm != MAP_FAILED && memcmp(sm, "hello-shm", 9) == 0) {
            memcpy(sm, "HELLO-SHM", 9);
            if (msync(sm, 14, MS_SYNC) == 0 && munmap(sm, 14) == 0) {
                char verify[16] = {0};
                lseek(sfd, 0, SEEK_SET);
                if (read(sfd, verify, 9) == 9 && memcmp(verify, "HELLO-SHM", 9) == 0) shm_ok = 1;
            }
        }
        close(sfd);
        shm_unlink("/posix_shm_test");
    }
    check(shm_ok, "shm_open + file-backed mmap MAP_SHARED + msync");

    /* AF_UNIX bidirectional socketpair. */
    int sp[2] = {-1, -1};
    int sp_ok = 0;
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sp) == 0) {
        char b1[8] = {0}, b2[8] = {0};
        if (write(sp[0], "ping", 4) == 4 && read(sp[1], b1, 4) == 4 &&
            write(sp[1], "pong", 4) == 4 && read(sp[0], b2, 4) == 4 &&
            memcmp(b1, "ping", 4) == 0 && memcmp(b2, "pong", 4) == 0) {
            sp_ok = 1;
        }
        close(sp[0]);
        close(sp[1]);
    }
    check(sp_ok, "socketpair(AF_UNIX, SOCK_STREAM) bidirectional");

    memory_files();
    large_files();
    local_sockets();
    shared_memory();
    events();
    other_programs();
    sysv_messages();
    killed_programs();
    pseudoterminals();
    for_commands();
    streams();
    arguments();
    processes();
    for_x11();

    /* POSIX threads: create, mutex, once, TLS key, yield, join. */
    int pth_ok = 0;
    if (pthread_key_create(&test_key, NULL) == 0) {
        pthread_t t1 = 0, t2 = 0;
        int a1 = 17, a2 = 25;
        void *r1 = NULL, *r2 = NULL;
        if (pthread_create(&t1, NULL, worker_thread, &a1) == 0 &&
            pthread_create(&t2, NULL, worker_thread, &a2) == 0 &&
            pthread_join(t1, &r1) == 0 && pthread_join(t2, &r2) == 0) {
            pthread_t self = pthread_self();
            pth_ok = t1 != t2 && t1 != self && t2 != self &&
                     test_shared_sum == 42 * 16 && test_once_count == 1 &&
                     r1 == &a1 && r2 == &a2;
        }
        pthread_key_delete(test_key);
    }
    check(pth_ok, "pthreads (create, mutex, once, TLS key, join)");

    /* ITIMER_VIRTUAL and ITIMER_PROF get/set. */
    struct itimerval vt = {{0, 0}, {0, 50000}}, vt_old = {{0, 0}, {0, 0}};
    int it_ok = setitimer(ITIMER_VIRTUAL, &vt, NULL) == 0 &&
                getitimer(ITIMER_VIRTUAL, &vt_old) == 0 &&
                setitimer(ITIMER_PROF, &vt, NULL) == 0 &&
                getitimer(ITIMER_PROF, &vt_old) == 0;
    struct itimerval zero = {{0, 0}, {0, 0}};
    setitimer(ITIMER_VIRTUAL, &zero, NULL);
    setitimer(ITIMER_PROF, &zero, NULL);
    check(it_ok, "setitimer/getitimer ITIMER_VIRTUAL + ITIMER_PROF");

    /* Entropy: getrandom() + /dev/urandom. */
    unsigned char r1[32] = {0}, r2[32] = {0};
    int rand_ok = getrandom(r1, sizeof r1, 0) == (ssize_t)sizeof r1;
    int ufd = open("/dev/urandom", O_RDONLY);
    if (ufd >= 0) {
        rand_ok &= read(ufd, r2, sizeof r2) == (ssize_t)sizeof r2;
        close(ufd);
    } else {
        rand_ok = 0;
    }
    int nonzero = 0;
    for (size_t i = 0; i < sizeof r1; i++) nonzero |= (r1[i] | r2[i]);
    rand_ok &= nonzero != 0 && memcmp(r1, r2, sizeof r1) != 0;
    check(rand_ok, "getrandom() and /dev/urandom entropy");

    /* C audio status API (returns 0/1 if svc.audio is present, -1 with ENOENT otherwise). */
    uint64_t frames = 0;
    int astat = delta_audio_status(&frames);
    check(astat >= 0 || errno == ENOENT, "delta_audio_status() C API");

    /* Hardware FPU/SSE + libm + strtod accuracy. */
    char *dend = NULL;
    double parsed = strtod(" -12.75e2!", &dend);
    int hex_ok = strtod("0x1.8p4f", &dend) == 24.0 && *dend == 'f' && strtod("0.1", NULL) == 0.1;
    parsed = strtod(" -12.75e2!", &dend);
    int math_ok = hex_ok && fabs(sqrt(2.0) - M_SQRT2) < 1e-12 &&
                  fabs(sin(M_PI / 6.0) - 0.5) < 1e-12 &&
                  fabs(cos(M_PI / 3.0) - 0.5) < 1e-12 &&
                  fabs(atan2(1.0, 1.0) - M_PI_4) < 1e-12 &&
                  fabs(pow(2.0, 10.0) - 1024.0) < 1e-9 &&
                  fabs(log(M_E) - 1.0) < 1e-12 &&
                  fabs(exp(1.0) - M_E) < 1e-12 &&
                  floor(-2.3) == -3.0 && ceil(2.3) == 3.0 &&
                  fabs(fmod(5.5, 2.0) - 1.5) < 1e-12 &&
                  fabsf(sqrtf(9.0f) - 3.0f) < 1e-6f &&
                  fabsf(sinf(0.5f) - (float)sin(0.5)) < 1e-6f &&
                  fabs(parsed - (-1275.0)) < 1e-9 && dend != NULL && *dend == '!';
    check(math_ok, "hardware FPU/SSE + libm + strtod");

    /* Concurrent SMP FPU/SSE state isolation across threads. */
    double fa = 1.25, fb = 7.5;
    pthread_t ft1 = 0, ft2 = 0;
    int fpu_smp_ok = 0;
    if (pthread_create(&ft1, NULL, fpu_worker, &fa) == 0 &&
        pthread_create(&ft2, NULL, fpu_worker, &fb) == 0 &&
        pthread_join(ft1, NULL) == 0 && pthread_join(ft2, NULL) == 0) {
        /* Each thread adds 500 * 0.5 = 250.0 to its seed (since sin^2 + cos^2 == 1). */
        fpu_smp_ok = fabs(fa - 251.25) < 1e-9 && fabs(fb - 257.5) < 1e-9;
    }
    check(fpu_smp_ok, "SMP concurrent FPU/SSE context save/restore");
    joined_blocks();
    remapped();

    printf(failures ? "POSIX FAILED (%d)\n" : "POSIX OK\n", failures);
    return failures != 0;
}
