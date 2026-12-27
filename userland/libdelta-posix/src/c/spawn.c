/* posix_spawn and the exec family, for C programs (libdelta-posix). The new program is started
 * from its file, and the steps of the file actions are done when it starts. */
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <spawn.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern char **environ;
int __delta_spawn(const char *path, char *const argv[], char *const envp[],
                  const struct __spawn_action *actions, int count);

int posix_spawn_file_actions_init(posix_spawn_file_actions_t *a) {
    a->count = 0;
    return 0;
}

int posix_spawn_file_actions_destroy(posix_spawn_file_actions_t *a) {
    for (int i = 0; i < a->count; i++) free(a->steps[i].path);
    a->count = 0;
    return 0;
}

static int step(posix_spawn_file_actions_t *a, int kind, int fd, int new, int flags,
                const char *path) {
    if (a->count >= __SPAWN_STEPS) return ENOMEM;
    if (fd < 0 || new < 0) return EBADF;
    char *copy = NULL;
    if (path && !(copy = strdup(path))) return ENOMEM;
    a->steps[a->count++] = (struct __spawn_action){kind, fd, new, flags, copy};
    return 0;
}

int posix_spawn_file_actions_addclose(posix_spawn_file_actions_t *a, int fd) {
    return step(a, 1, fd, 0, 0, NULL);
}

int posix_spawn_file_actions_adddup2(posix_spawn_file_actions_t *a, int fd, int new) {
    return step(a, 2, fd, new, 0, NULL);
}

int posix_spawn_file_actions_addopen(posix_spawn_file_actions_t *a, int fd, const char *path,
                                     int flags, mode_t mode) {
    (void)mode;
    return step(a, 3, fd, 0, flags, path);
}

int posix_spawnattr_init(posix_spawnattr_t *attr) {
    attr->flags = 0;
    return 0;
}

int posix_spawnattr_destroy(posix_spawnattr_t *attr) {
    (void)attr;
    return 0;
}

int posix_spawn(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions,
                const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    (void)attr;
    int result = __delta_spawn(path, argv, envp ? envp : environ, actions ? actions->steps : NULL,
                               actions ? actions->count : 0);
    if (result < 0) return -result;
    if (pid) *pid = result;
    return 0;
}

/* Finds `name` like a shell: names with a slash as they are, others in PATH (by default
 * /system/apps:/system/bin:/user/apps), also as `name.hsapp`. Returns 0 or ENOENT. */
static int find_program(const char *name, char *path, size_t size) {
    if (strchr(name, '/')) {
        if (strlen(name) >= size) return ENAMETOOLONG;
        strcpy(path, name);
        return 0;
    }
    const char *list = getenv("PATH");
    if (!list) list = "/system/apps:/system/bin:/user/apps";
    while (*list) {
        size_t len = strcspn(list, ":");
        for (int hsapp = 0; hsapp < 2; hsapp++) {
            if (len + strlen(name) + 8 >= size) continue;
            memcpy(path, list, len);
            path[len] = '/';
            strcpy(path + len + 1, name);
            if (hsapp) strcat(path, ".hsapp");
            if (access(path, 0) == 0) return 0;
        }
        list += len + (list[len] == ':');
    }
    return ENOENT;
}

/* Commands without a file of their own: `ls` is /system/bin/busybox with the name "ls". The names
 * are in lists next to the programs, one in each line. */
static int find_applet(const char *name, char *path) {
    static const char *const programs[] = {"/system/bin/busybox", "/system/bin/nettools", "/system/bin/systools"};
    size_t len = strlen(name);
    if (!len || len > 30 || strchr(name, '/')) return ENOENT;
    char wanted[34] = "\n", list[4096] = "\n";
    strcat(strcpy(wanted + 1, name), "\n");
    int error = errno, result = ENOENT;
    for (int i = 0; i < 3 && result; i++) {
        int fd = open(strcat(strcpy(path, programs[i]), ".applets"), O_RDONLY | O_CLOEXEC);
        if (fd < 0) continue;
        ssize_t got = read(fd, list + 1, sizeof list - 2);
        close(fd);
        list[got > 0 ? got + 1 : 1] = 0;
        if (strstr(list, wanted)) {
            strcpy(path, programs[i]);
            result = 0;
        }
    }
    errno = error;
    return result;
}

int execv(const char *path, char *const argv[]) { return execve(path, argv, environ); }

int execvpe(const char *name, char *const argv[], char *const envp[]) {
    char path[256];
    int result = find_program(name, path, sizeof path);
    if (result == ENOENT) result = find_applet(name, path);
    if (result) {
        errno = result;
        return -1;
    }
    execve(path, argv, envp);
    if (errno != ENOEXEC) return -1;
    /* A file with text is a script for the shell (POSIX). */
    size_t count = 0;
    while (argv[count]) count++;
    char **all = malloc((count + 3) * sizeof *all);
    if (!all) return -1;
    all[0] = "sh";
    all[1] = path;
    for (size_t i = 1; i <= count; i++) all[i + 1] = argv[i];
    if (!count) all[2] = NULL;
    execve("/bin/sh", all, envp);
    free(all);
    return -1;
}

int execvp(const char *name, char *const argv[]) { return execvpe(name, argv, environ); }

/* The arguments of execl and friends, as an array. At most 63 of them. */
#define LIST_ARGUMENTS(first, extra)                                                            \
    char *argv[64];                                                                             \
    int count = 0;                                                                              \
    va_list list;                                                                               \
    va_start(list, first);                                                                      \
    argv[count++] = (char *)first;                                                              \
    while (argv[count - 1] && count < 63) argv[count++] = va_arg(list, char *);                \
    argv[count] = NULL;                                                                         \
    extra;                                                                                      \
    va_end(list)

int execl(const char *path, const char *arg, ...) {
    LIST_ARGUMENTS(arg, (void)0);
    return execv(path, argv);
}

int execlp(const char *name, const char *arg, ...) {
    LIST_ARGUMENTS(arg, (void)0);
    return execvp(name, argv);
}

int execle(const char *path, const char *arg, ...) {
    char **envp;
    LIST_ARGUMENTS(arg, envp = va_arg(list, char **));
    return execve(path, argv, envp);
}

/* Names without a slash are looked for in PATH, which is /system/apps without it. Programs
 * there are folders like Name.hsapp, so `name` also finds `name.hsapp`. */
int posix_spawnp(pid_t *pid, const char *name, const posix_spawn_file_actions_t *actions,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    char path[256];
    int result = find_program(name, path, sizeof path);
    if (result == ENOENT) result = find_applet(name, path);
    if (result) return result;
    return posix_spawn(pid, path, actions, attr, argv, envp);
}
