/* Device numbers (libdelta-posix). */
#ifndef _SYS_SYSMACROS_H
#define _SYS_SYSMACROS_H
#ifdef __cplusplus
extern "C" {
#endif
#define major(dev) ((unsigned int)(((dev) >> 8) & 0xfff))
#define minor(dev) ((unsigned int)(((dev) & 0xff) | (((dev) >> 12) & 0xfff00)))
#define makedev(ma, mi) ((((ma) & 0xfffULL) << 8) | ((mi) & 0xffULL) | (((mi) & 0xfff00ULL) << 12))
#ifdef __cplusplus
}
#endif
#endif
