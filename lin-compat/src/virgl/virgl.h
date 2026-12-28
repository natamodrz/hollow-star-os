/* OpenGL for programs made for Linux: Mesa of the Linux system turns it into the commands of virgl
 * (`GALLIUM_DRIVER=virpipe`) and believes to send them to a server through a socket. This is the server,
 * in the same process, and it draws with the parts of `libdelta-posix` that are below OpenGL ES 2.0:
 * the graphics of the Mac around a virtual machine, or the processor. */
#ifndef LINUX_VIRGL_H
#define LINUX_VIRGL_H

#include <stddef.h>

struct virgl;
struct virgl *virgl_open(void);
void virgl_close(struct virgl *link);
/* Takes all bytes, and does what they say. Returns 0 if they make no sense: the link is dead then. */
int virgl_take(struct virgl *link, const void *from, size_t count);
/* Answers that wait. Returns how many bytes it gave. */
size_t virgl_give(struct virgl *link, void *to, size_t most);

#endif
