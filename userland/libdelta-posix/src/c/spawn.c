/* posix_spawn, for C programs (libdelta-posix). There is no fork: the new program is started
 * from its file, and the steps of the file actions are done when it starts. */
#include <errno.h>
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

/* Names without a slash are looked for in PATH, which is /system/apps without it. Programs
 * there are folders like Name.hsapp, so `name` also finds `name.hsapp`. */
int posix_spawnp(pid_t *pid, const char *name, const posix_spawn_file_actions_t *actions,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    if (strchr(name, '/')) return posix_spawn(pid, name, actions, attr, argv, envp);
    const char *list = getenv("PATH");
    if (!list) list = "/system/apps:/system/bin:/user/apps";
    char path[256];
    int result = ENOENT;
    while (*list) {
        size_t len = strcspn(list, ":");
        for (int hsapp = 0; hsapp < 2; hsapp++) {
            if (len + strlen(name) + 8 >= sizeof path) continue;
            memcpy(path, list, len);
            path[len] = '/';
            strcpy(path + len + 1, name);
            if (hsapp) strcat(path, ".hsapp");
            if (access(path, 0) == 0) return posix_spawn(pid, path, actions, attr, argv, envp);
        }
        list += len + (list[len] == ':');
    }
    return result;
}
