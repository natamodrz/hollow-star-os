/* Checks the POSIX layer of libdelta-posix (TBA-7 stage 2). Started as "PosixTest child", it is
 * the program on the other end of the pipes. Prints "POSIX OK" when everything works. */
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/select.h>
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

/* Reads the pipe to its end; writes upper-case text to stdout; ends with 7. */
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

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "child")) return child(argc, argv);
    if (argc > 2 && !strcmp(argv[1], "exec")) return replaced(argv);
    printf("POSIX test, %d argument(s):", argc);
    for (int i = 0; i < argc; i++) printf(" [%s]", argv[i]);
    printf("\n");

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

    printf(failures ? "POSIX FAILED (%d)\n" : "POSIX OK\n", failures);
    return failures != 0;
}
