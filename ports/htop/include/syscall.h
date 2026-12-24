/* For htop: Hollow Star OS has no system calls of Linux. Answers ENOSYS, as an old Linux would. */
#ifndef HTOP_SYSCALL_H
#define HTOP_SYSCALL_H
#include <errno.h>
#define SYS_ioprio_get 1
#define SYS_ioprio_set 2
#define SYS_capget 3
static inline long htop_no_syscall(void) { errno = ENOSYS; return -1; }
#define syscall(...) htop_no_syscall()
#endif
