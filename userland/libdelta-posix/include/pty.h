#ifndef _PTY_H
#define _PTY_H
#include <sys/ioctl.h>
#include <sys/types.h>
#include <termios.h>
#ifdef __cplusplus
extern "C" {
#endif
/* A pseudoterminal. `name` gets an empty text: only the descriptors lead to it. The settings are always
 * those of a new terminal. `slave` becomes a terminal with `login_tty`. */
int openpty(int *master, int *slave, char *name, const struct termios *settings, const struct winsize *size);
/* `slave` becomes the terminal of this program and of those that it starts. The program goes on with
 * another process id; the old one has the program /system/bin/pty, which ends in the same way. */
int login_tty(int slave);
pid_t forkpty(int *master, char *name, const struct termios *settings, const struct winsize *size);
#ifdef __cplusplus
}
#endif
#endif
