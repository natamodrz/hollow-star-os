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
#ifndef WCOREDUMP
#define WCOREDUMP(status) (((status) & 0x80) != 0)
#endif
#ifndef WUNTRACED
#define WUNTRACED 2
#endif
#ifndef WCONTINUED
#define WCONTINUED 8
#endif
#define WIFSTOPPED(s) 0
#define WSTOPSIG(s) 0
#define WIFCONTINUED(s) 0
#endif
