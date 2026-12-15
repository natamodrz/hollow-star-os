#ifndef _SPAWN_H
#define _SPAWN_H
#include <sys/types.h>
#define __SPAWN_STEPS 16
#ifdef __cplusplus
extern "C" {
#endif
struct __spawn_action {
    int kind; /* 1 close, 2 dup2, 3 open */
    int fd;
    int new;
    int flags;
    char *path;
};
typedef struct {
    int count;
    struct __spawn_action steps[__SPAWN_STEPS];
} posix_spawn_file_actions_t;
typedef struct {
    int flags;
} posix_spawnattr_t;
int posix_spawn(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions,
                const posix_spawnattr_t *attr, char *const argv[], char *const envp[]);
int posix_spawnp(pid_t *pid, const char *name, const posix_spawn_file_actions_t *actions,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]);
int posix_spawn_file_actions_init(posix_spawn_file_actions_t *actions);
int posix_spawn_file_actions_destroy(posix_spawn_file_actions_t *actions);
int posix_spawn_file_actions_addclose(posix_spawn_file_actions_t *actions, int fd);
int posix_spawn_file_actions_adddup2(posix_spawn_file_actions_t *actions, int fd, int new);
int posix_spawn_file_actions_addopen(posix_spawn_file_actions_t *actions, int fd,
                                     const char *path, int flags, mode_t mode);
int posix_spawnattr_init(posix_spawnattr_t *attr);
int posix_spawnattr_destroy(posix_spawnattr_t *attr);
#ifdef __cplusplus
}
#endif
#endif
