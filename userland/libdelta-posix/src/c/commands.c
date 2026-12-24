/* Commands for the shell (system, popen), and waiting with wait3 and wait4. */
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

#define SHELL "/system/bin/bash"

static void run(const char *command) {
    /* So that the commands of BusyBox work too, as in the Terminal. */
    setenv("BASH_ENV", "/system/etc/bash.bashrc", 0);
    execl(SHELL, "bash", "-c", command, (char *)NULL);
    _exit(127);
}

static int wait_for(pid_t pid) {
    int status = 0;
    while (waitpid(pid, &status, 0) < 0)
        if (errno != EINTR) return -1;
    return status;
}

int system(const char *command) {
    if (!command) return access(SHELL, X_OK) == 0;
    /* The keys of the terminal are for the command. */
    void (*interrupt)(int) = signal(SIGINT, SIG_IGN), (*quit)(int) = signal(SIGQUIT, SIG_IGN);
    pid_t pid = fork();
    if (pid == 0) {
        signal(SIGINT, interrupt);
        signal(SIGQUIT, quit);
        run(command);
    }
    int status = pid < 0 ? -1 : wait_for(pid);
    int error = errno;
    signal(SIGINT, interrupt);
    signal(SIGQUIT, quit);
    errno = error;
    return status;
}

/* The files of popen, and their programs. */
static struct {
    FILE *file;
    pid_t pid;
} running[16];

FILE *popen(const char *command, const char *mode) {
    int writes = *mode == 'w', ends[2], place = 0;
    if (!writes && *mode != 'r') {
        errno = EINVAL;
        return NULL;
    }
    while (place < 16 && running[place].file) place++;
    if (place == 16) {
        errno = EMFILE;
        return NULL;
    }
    if (pipe2(ends, O_CLOEXEC)) return NULL;
    int ours = ends[writes], theirs = ends[!writes];
    FILE *file = fdopen(ours, writes ? "w" : "r");
    pid_t pid = file ? fork() : -1;
    if (pid == 0) {
        /* dup2 takes away O_CLOEXEC, but not from a descriptor that is in its place already. */
        if (theirs == !writes) fcntl(theirs, F_SETFD, 0);
        else dup2(theirs, !writes);
        run(command);
    }
    int error = errno;
    close(theirs);
    if (pid < 0) {
        if (file) fclose(file);
        else close(ours);
        errno = error;
        return NULL;
    }
    running[place].file = file;
    running[place].pid = pid;
    return file;
}

int pclose(FILE *file) {
    for (int i = 0; i < 16; i++) {
        if (!file || running[i].file != file) continue;
        running[i].file = NULL;
        fclose(file);
        return wait_for(running[i].pid);
    }
    errno = ECHILD;
    return -1;
}

pid_t wait4(pid_t pid, int *status, int options, struct rusage *usage) {
    if (usage) memset(usage, 0, sizeof *usage);
    return waitpid(pid, status, options);
}

pid_t wait3(int *status, int options, struct rusage *usage) { return wait4(-1, status, options, usage); }
