#ifndef _SYS_WAIT_H
#define _SYS_WAIT_H
#include <sys/types.h>
#define WNOHANG 1
#define WEXITSTATUS(s) (((s) >> 8) & 0xff)
#define WIFEXITED(s) (((s) & 0x7f) == 0)
#define WIFSIGNALED(s) 0
#define WTERMSIG(s) 0
pid_t waitpid(pid_t pid, int *status, int options);
pid_t wait(int *status);
#endif
