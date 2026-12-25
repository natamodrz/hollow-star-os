#ifndef _UNISTD_H
#define _UNISTD_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
#define _POSIX_TIMERS 200809L
#define _POSIX_THREAD_SAFE_FUNCTIONS 200809L
#define _POSIX_MONOTONIC_CLOCK 200809L
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
#define _SC_ARG_MAX 0
#define _SC_CLK_TCK 2
#define _SC_OPEN_MAX 4
#define _SC_PAGESIZE 30
#define _SC_PAGE_SIZE _SC_PAGESIZE
#define _SC_NPROCESSORS_CONF 83
#define _SC_PHYS_PAGES 85
#define _SC_NPROCESSORS_ONLN 84
extern char **environ;
ssize_t read(int fd, void *data, size_t count);
ssize_t write(int fd, const void *data, size_t count);
off_t lseek(int fd, off_t offset, int whence);
ssize_t pread(int fd, void *data, size_t count, off_t offset);
ssize_t pwrite(int fd, const void *data, size_t count, off_t offset);
int close(int fd);
int dup(int fd);
int dup2(int fd, int newfd);
int pipe(int fds[2]);
int pipe2(int fds[2], int flags);
int unlink(const char *path);
int rmdir(const char *path);
/* AT_FDCWD or absolute paths only; AT_REMOVEDIR removes a folder. */
int unlinkat(int dirfd, const char *path, int flags);
int access(const char *path, int mode);
int chdir(const char *path);
char *getcwd(char *out, size_t size);
int isatty(int fd);
char *ttyname(int fd);
pid_t getpid(void);
pid_t getppid(void);
pid_t getpgrp(void);
pid_t getpgid(pid_t pid);
int pause(void);
pid_t setsid(void);
int setpgid(pid_t pid, pid_t group);
int setpgrp(void);
pid_t tcgetpgrp(int fd);
int tcsetpgrp(int fd, pid_t group);
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int gethostname(char *name, size_t size);
long sysconf(int name);
unsigned int sleep(unsigned int seconds);
int usleep(unsigned int microseconds);
/* fork copies the program (vfork does the same); exec* replace it and keep the process id. */
pid_t fork(void);
pid_t vfork(void);
int execve(const char *path, char *const argv[], char *const envp[]);
int execv(const char *path, char *const argv[]);
int execvp(const char *name, char *const argv[]);
int execvpe(const char *name, char *const argv[], char *const envp[]);
int execl(const char *path, const char *arg, ...);
int execlp(const char *name, const char *arg, ...);
int execle(const char *path, const char *arg, ...);
_Noreturn void _exit(int code);
extern char *optarg;
extern int optind, opterr, optopt;
int getopt(int argc, char *const argv[], const char *options);
unsigned int alarm(unsigned int seconds);
unsigned int ualarm(unsigned int micros, unsigned int interval);
int chown(const char *path, uid_t user, gid_t group);
int fchown(int fd, uid_t user, gid_t group);
int lchown(const char *path, uid_t user, gid_t group);
int chroot(const char *path);
int fchdir(int fd);
int link(const char *from, const char *to);
int symlink(const char *target, const char *path);
ssize_t readlink(const char *path, char *out, size_t size);
int setuid(uid_t user);
int setgid(gid_t group);
int seteuid(uid_t user);
int setegid(gid_t group);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int ttyname_r(int fd, char *out, size_t size);
int ftruncate(int fd, off_t length);
int truncate(const char *path, off_t length);
int fsync(int fd);
int fdatasync(int fd);
void sync(void);
int nice(int increment);
pid_t getsid(pid_t pid);
int getpagesize(void);
char *getlogin(void);
int sethostname(const char *name, size_t length);
#define _PC_LINK_MAX 0
#define _PC_NAME_MAX 3
#define _PC_PATH_MAX 4
#define _PC_PIPE_BUF 5
long pathconf(const char *path, int name);
long fpathconf(int fd, int name);
#define _POSIX_VERSION 200809L
int getgroups(int size, gid_t list[]);
char *getusershell(void);
void setusershell(void);
void endusershell(void);
#ifdef __cplusplus
}
#endif
#endif
