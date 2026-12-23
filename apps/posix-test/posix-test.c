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
#include <sched.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define SELF "/system/apps/PosixTest.hsapp"

static int failures;

static void check(int ok, const char *what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failures++;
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

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "child")) return child(argc, argv);
    if (argc > 2 && !strcmp(argv[1], "exec")) return replaced(argv);
    if (argc > 2 && !strcmp(argv[1], "say")) return say(argc, argv);
    if (argc > 1 && !strcmp(argv[1], "copy")) return copy();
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

    printf(failures ? "POSIX FAILED (%d)\n" : "POSIX OK\n", failures);
    return failures != 0;
}
