/* What fontconfig wants and our C library does not have. */
#ifndef FONTCONFIG_COMPAT_H
#define FONTCONFIG_COMPAT_H
/* Files have no locks here: `fcntl` refuses these, and fontconfig goes on. */
#define F_WRLCK 1
#define F_UNLCK 2
struct flock {
    short l_type, l_whence;
    long l_start, l_len;
    int l_pid;
};
#define timercmp(a, b, by) ((a)->tv_sec == (b)->tv_sec ? (a)->tv_usec by(b)->tv_usec : (a)->tv_sec by(b)->tv_sec)
#endif
