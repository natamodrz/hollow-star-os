#ifndef _SYS_IOCTL_H
#define _SYS_IOCTL_H
struct winsize {
    unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel;
};
#define TIOCGWINSZ 0x5413
/* Asked of the terminal, which keeps its own size: always fails. */
#define TIOCSWINSZ 0x5414
int ioctl(int fd, unsigned long request, ...);
#endif
