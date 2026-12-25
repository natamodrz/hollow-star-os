#ifndef _SYS_IOCTL_H
#define _SYS_IOCTL_H
#ifdef __cplusplus
extern "C" {
#endif
struct winsize {
    unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel;
};
/* How many bytes a socket has to read; at most 4096 are counted. */
#define FIONREAD 0x541B
/* `O_NONBLOCK` as an `int`. */
#define FIONBIO 0x5421
#define TIOCSCTTY 0x540E
/* tcgetpgrp and tcsetpgrp. */
#define TIOCGPGRP 0x540F
#define TIOCSPGRP 0x5410
#define TIOCGWINSZ 0x5413
/* For pseudoterminals (<pty.h>). Other terminals keep their own size. */
#define TIOCSWINSZ 0x5414
int ioctl(int fd, unsigned long request, ...);
#ifdef __cplusplus
}
#endif
#endif
