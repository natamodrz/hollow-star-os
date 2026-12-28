/* OpenGL of the Linux system (Mesa) with the graphics of the Mac around a virtual machine. With
 * `GALLIUM_DRIVER=virpipe` Mesa connects to the server of virgl. No server runs: what goes to its
 * socket comes to `virgl/virgl.c`, in the same process. */
#include "linux.h"

#include <errno.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/un.h>

#include "virgl/virgl.h"

volatile int drawing_used;

#ifdef __x86_64__

#define SERVER "/tmp/.virgl_test"

static struct {
    int used, fd;
    struct virgl *link; /* 0 in a child of `fork`: the pictures belong to its parent */
} links[16];
/* Own, because drawing may wait for the Mac while other threads go on. */
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static int is_child;

/* gpu.rs of libdelta-posix */
extern int delta_host3d_known(void);

int drawing_known(void) { return delta_host3d_known(); }

static int find(int fd) {
    for (size_t i = 0; i < sizeof links / sizeof *links; i++)
        if (links[i].used && links[i].fd == fd) return (int)i;
    return -1;
}

int drawing_connect(int fd, const void *address, size_t length, long *answer) {
    const struct sockaddr_un *to = address;
    size_t head = offsetof(struct sockaddr_un, sun_path);
    if (!to || length < head + sizeof SERVER || to->sun_family != AF_UNIX) return 0;
    if (memcmp(to->sun_path, SERVER, sizeof SERVER)) return 0;
    pthread_mutex_lock(&lock);
    *answer = is_child || find(fd) >= 0 ? -ECONNREFUSED : -EMFILE;
    for (size_t i = 0; *answer == -EMFILE && i < sizeof links / sizeof *links; i++) {
        if (links[i].used) continue;
        links[i].link = virgl_open();
        links[i].fd = fd;
        links[i].used = links[i].link != 0;
        if (links[i].used) drawing_used = 1;
        *answer = links[i].used ? 0 : -ENOMEM;
    }
    pthread_mutex_unlock(&lock);
    return 1;
}

int drawing_call(const struct frame *f, long *answer) {
    struct iovec one = {(void *)f->rsi, f->rdx};
    const struct iovec *parts = &one;
    long count = 1;
    enum { READ, WRITE, READ_PARTS = 19, WRITE_PARTS };
    switch (f->rax) {
    case READ_PARTS:
    case WRITE_PARTS: parts = (const struct iovec *)f->rsi, count = f->rdx; /* fall through */
    case READ:
    case WRITE: break;
    default: return 0;
    }
    pthread_mutex_lock(&lock);
    int i = find((int)f->rdi), writes = f->rax == WRITE || f->rax == WRITE_PARTS;
    if (i >= 0) {
        struct virgl *link = links[i].link;
        *answer = writes && !link ? -EPIPE : 0;
        for (long k = 0; link && k < count && *answer >= 0; k++) {
            if (writes && !virgl_take(link, parts[k].iov_base, parts[k].iov_len)) *answer = -EPIPE;
            else *answer += writes ? parts[k].iov_len : virgl_give(link, parts[k].iov_base, parts[k].iov_len);
        }
    }
    pthread_mutex_unlock(&lock);
    return i >= 0;
}

void close_drawing(int fd) {
    if (!drawing_used) return;
    pthread_mutex_lock(&lock);
    int i = find(fd);
    if (i >= 0) {
        virgl_close(links[i].link);
        links[i].used = 0;
    }
    pthread_mutex_unlock(&lock);
}

void drawing_forked(void) {
    if (!drawing_used) return;
    pthread_mutex_init(&lock, 0);
    is_child = 1;
    for (size_t i = 0; i < sizeof links / sizeof *links; i++) links[i].link = 0;
}

#else

int drawing_known(void) { return 0; }
int drawing_connect(int fd, const void *address, size_t length, long *answer) {
    (void)fd, (void)address, (void)length, (void)answer;
    return 0;
}
int drawing_call(const struct frame *f, long *answer) {
    (void)f, (void)answer;
    return 0;
}
void close_drawing(int fd) { (void)fd; }
void drawing_forked(void) {}

#endif
