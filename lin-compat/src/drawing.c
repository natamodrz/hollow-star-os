/* OpenGL of the Linux system (Mesa) with the graphics of the Mac around a virtual machine. With
 * `GALLIUM_DRIVER=virpipe` Mesa connects to the server of virgl. No server runs: what goes to its
 * socket comes to this file, in the same process. Hollow Star VM has a server of its own for OpenGL 3.3
 * (`host_3d::VIRGL`), which gets everything as it is. Without that, `virgl/virgl.c` is the server. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/un.h>

#include "virgl/virgl.h"

volatile int drawing_used;

#ifdef __x86_64__

#define SERVER "/tmp/.virgl_test"

enum { KNOWS_VIRGL = 16, SAY = 31, HEAR = 32, END = 33 }; /* host_3d of delta-abi */
/* Messages of `vtest_protocol.h`. Those from `PING` to `PUT2` end here, and the server never sees them. */
enum { CAPS = 1, NEW, DROP, GET, PUT, COMMANDS, WAIT, HELLO, MORE_CAPS, PING, VERSION, NEW2, GET2, PUT2 };
enum { FORMS = 256, FORM_COUNT = 512 }; /* of our own server: bytes of a pixel or block of each format */

/* From version 2 of the protocol on, Mesa shares the memory of every resource with the server. That
 * server is this file, in the same process, so the memory is not really shared with anybody. With
 * version 0, Mesa puts parts of a picture at wrong places if its width is not a multiple of 16. */
struct resource {
    struct resource *next;
    uint32_t id, target, format, width, height;
    uint8_t *at; /* 0 until Mesa has mapped it */
    size_t size;
    /* Several threads of a program make resources at once, and each fetches the descriptor of its own. */
    pthread_t by;
    struct resource *later; /* in `owed` or `given` */
    int fd; /* in `given` */
};

/* What one thread has written of its message, and the answers that it has not read yet. Threads share the
 * socket, and Mesa writes a message in parts without holding up the others, so their parts mix. */
struct talk {
    struct talk *next;
    pthread_t by;
    union { uint32_t words[13]; uint8_t bytes[52]; } head;
    size_t have, body; /* bytes of the head, and those of the message that still come behind it */
    uint8_t *rest; /* what came behind the head */
    size_t came, room;
    uint8_t *here; /* answers */
    size_t at, size;
};

/* A link to the server in Hollow Star VM. Only the heads of messages matter here: they tell how long a
 * message is, and how many bytes come back. */
struct far {
    uint32_t number;
    struct resource *resources[64];
    struct resource *owed, *given; /* Mesa gets a descriptor for these, and has one but not their memory */
    struct talk *talks, *asked; /* `asked` gets the `wait` bytes of answers that the server still has */
    size_t staged, wait;
    uint8_t stage[16384];
};

static struct {
    int used, fd;
    /* Both 0 in a child of `fork`: the pictures belong to its parent. */
    struct virgl *link;
    struct far *far;
} links[16];
/* 1 if that server is there, 2 if not. */
static int server;
static uint32_t far_number;
static uint8_t forms[FORM_COUNT];
static int has_forms;
/* Own, because drawing may wait for the Mac while other threads go on. */
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static int is_child;

/* gpu.rs of libdelta-posix */
extern int delta_host3d_known(void);
extern int delta_host3d_open(uint32_t pixels);
extern void delta_host3d_close(void);
extern uint32_t delta_host3d_features(void);
extern uint32_t *delta_host3d_command(uint32_t kind, uint32_t words);
extern int delta_host3d_submit(void);
extern const void *delta_host3d_answer(uint32_t bytes);

int drawing_known(void) { return delta_host3d_known(); }

unsigned drawing_features(void) {
    static unsigned features, asked;
    if (!asked && drawing_known() && delta_host3d_open(1)) features = delta_host3d_features();
    asked = 1;
    delta_host3d_close();
    return features;
}

int drawing_far(void) { return (drawing_features() & KNOWS_VIRGL) != 0; }

static int find(int fd) {
    for (size_t i = 0; i < sizeof links / sizeof *links; i++)
        if (links[i].used && links[i].fd == fd) return (int)i;
    return -1;
}

static volatile int givens; /* how many resources are in `given` of any link */

/* With the lock: the place in `given` of the resource with this descriptor, or 0. */
static struct resource **find_given(int fd) {
    for (size_t i = 0; i < sizeof links / sizeof *links; i++) {
        struct resource **place = links[i].used && links[i].far ? &links[i].far->given : 0;
        while (place && *place && (*place)->fd != fd) place = &(*place)->later;
        if (place && *place) return place;
    }
    return 0;
}

static void take_given(struct resource **place) {
    *place = (*place)->later;
    givens--;
}

/* Bytes that come back at once. */
#define ROOM (8u << 20)
#define PICTURE (4096 + (4u << 20))
#define MOST (256u << 20) /* bytes behind the head of a message */

static int far_known(void) {
    if (!server) {
        server = delta_host3d_open(ROOM / 4) && delta_host3d_features() & KNOWS_VIRGL ? 1 : 2;
        if (server == 2) delta_host3d_close();
    }
    return server == 1;
}

static int far_say(struct far *l, const void *from, size_t count) {
    while (count) {
        uint32_t some = count < 1 << 20 ? (uint32_t)count : 1 << 20;
        uint32_t *to = delta_host3d_command(SAY, 2 + (some + 3) / 4);
        if (!to) return 0;
        to[1 + (some + 3) / 4] = 0; /* what is behind the last byte */
        to[0] = l->number, to[1] = some;
        memcpy(to + 2, from, some);
        from = (const char *)from + some, count -= some;
    }
    return 1;
}

static int far_flush(struct far *l) {
    size_t count = l->staged;
    l->staged = 0;
    return far_say(l, l->stage, count);
}

/* Small parts are collected first: Mesa writes a head, a few words and the data one after another. */
static int far_add(struct far *l, const void *from, size_t count) {
    if (l->staged + count > sizeof l->stage && !far_flush(l)) return 0;
    if (count > sizeof l->stage) return far_say(l, from, count);
    memcpy(l->stage + l->staged, from, count);
    l->staged += count;
    return 1;
}

/* Gets the next `count` answers of the server. They stay until the next call for any link. */
static const void *far_hear(struct far *l, size_t count) {
    uint32_t *to = far_flush(l) ? delta_host3d_command(HEAR, 3) : 0;
    if (!to) return 0;
    to[0] = l->number, to[1] = PICTURE, to[2] = (uint32_t)count;
    return delta_host3d_answer((uint32_t)count);
}

/* Mesa takes the descriptor of the resource that it has made. Returns it too. */
static long far_pass(struct far *l, struct linux_message *to) {
    struct linux_addition *one = to->control;
    struct resource **place = &l->owed;
    while (*place && !pthread_equal((*place)->by, pthread_self())) place = &(*place)->later;
    if (!*place) place = &l->owed;
    struct resource *r = *place;
    if (!r || !to->count || !to->parts->iov_len || to->control_length < sizeof *one + sizeof(int)) return -EINVAL;
    int fd = open("/dev/null", O_RDWR | O_CLOEXEC);
    if (fd < 0) return -errno;
    *(char *)to->parts->iov_base = 0;
    *one = (struct linux_addition){sizeof *one + sizeof(int), SOL_SOCKET, SCM_RIGHTS};
    one->values[0] = fd;
    to->control_length = sizeof *one + sizeof(int);
    to->flags = 0;
    *place = r->later;
    r->fd = fd, r->later = l->given, l->given = r;
    givens++;
    return fd;
}

/* The talk of this thread. One that is over goes to the next thread that needs one. */
static struct talk *far_talk(struct far *l) {
    struct talk *over = 0;
    for (struct talk *t = l->talks; t; t = t->next) {
        if (pthread_equal(t->by, pthread_self())) return t;
        if (!t->have && t->at == t->size && !(l->wait && l->asked == t)) over = t;
    }
    if (!over) {
        over = calloc(1, sizeof *over);
        if (!over) return 0;
        over->next = l->talks, l->talks = over;
    }
    over->by = pthread_self();
    return over;
}

/* Puts an answer behind those that are here. */
static int far_keep(struct talk *t, const void *from, size_t count) {
    uint8_t *all = malloc(t->size - t->at + count);
    if (!all) return 0;
    if (t->here) memcpy(all, t->here + t->at, t->size - t->at);
    memcpy(all + (t->size - t->at), from, count);
    free(t->here);
    t->here = all, t->size += count - t->at, t->at = 0;
    return 1;
}

static int far_fetch(struct far *l) {
    while (l->wait) {
        size_t some = l->wait < ROOM ? l->wait : ROOM;
        const void *from = far_hear(l, some);
        if (!from || !far_keep(l->asked, from, some)) return 0;
        l->wait -= some;
    }
    return 1;
}

static struct resource **far_find(struct far *l, uint32_t id) {
    struct resource **place = &l->resources[id % 64];
    while (*place && (*place)->id != id) place = &(*place)->next;
    return place;
}

static void far_forget(struct far *l, struct resource **place) {
    struct resource *r = *place;
    if (!r) return;
    struct resource **in = &l->owed;
    while (*in && *in != r) in = &(*in)->later;
    if (*in) *in = r->later;
    for (in = &l->given; *in && *in != r;) in = &(*in)->later;
    if (*in) take_given(in);
    *place = r->next;
    free(r);
}

static int far_new(struct far *l, const uint32_t w[11]) {
    uint32_t head[12] = {10, NEW};
    memcpy(head + 2, w, 10 * sizeof *w);
    far_forget(l, far_find(l, w[0]));
    struct resource *r = calloc(1, sizeof *r);
    if (!r || !far_add(l, head, sizeof head)) return free(r), 0;
    *r = (struct resource){l->resources[w[0] % 64], w[0], w[1], w[2], w[4], w[5], 0, w[10], pthread_self(), 0, 0};
    l->resources[w[0] % 64] = r;
    if (r->size) {
        struct resource **last = &l->owed;
        while (*last) last = &(*last)->later;
        *last = r;
    }
    return 1;
}

/* Moves a part between the memory of a resource and the server, without what lies between its rows.
 * `w`: resource, level, x, y, z, width, height, depth, size, where it begins. */
static int far_move(struct far *l, uint32_t what, const uint32_t w[10]) {
    struct resource *r = *far_find(l, w[0]);
    if (!r || !r->at || w[1] > 20) return 1;
    size_t row = w[5], rows = 1, layers = 1, stride = row, layer = row;
    if (r->target) {
        uint32_t form = r->format < FORM_COUNT ? forms[r->format] : 0, side = form & 128 ? 4 : 1;
        size_t width = r->width >> w[1], height = r->height >> w[1];
        if (!(form & 127) || (w[5] | w[6] | w[7]) >> 16 || (r->width | r->height) >> 16) return 1;
        row = (w[5] + side - 1) / side * (form & 127), rows = (w[6] + side - 1) / side, layers = w[7];
        stride = ((width ? width : 1) + side - 1) / side * (form & 127);
        layer = ((height ? height : 1) + side - 1) / side * stride;
    }
    size_t all = row * rows * layers;
    if (!all || all > 128 << 20 || row > stride) return 1;
    if (w[9] + layer * (layers - 1) + stride * (rows - 1) + row > r->size) return 1;
    uint32_t head[13] = {11, what, w[0], w[1], r->target ? row : 0, r->target ? row * rows : 0,
                         w[2], w[3], w[4], w[5], w[6], w[7], all};
    if (!far_add(l, head, sizeof head)) return 0;
    size_t at_once = row > ROOM ? 1 : ROOM / row, ready = 0;
    const uint8_t *from = 0;
    /* A buffer may be longer than what comes back at once. */
    for (size_t at = 0; what == GET && !r->target && at < all; at += ROOM) {
        size_t some = all - at < ROOM ? all - at : ROOM;
        if (!(from = far_hear(l, some))) return 0;
        memcpy(r->at + w[9] + at, from, some);
    }
    if (what == GET && !r->target) return 1;
    for (size_t i = 0; i < rows * layers; i++) {
        uint8_t *here = r->at + w[9] + i / rows * layer + i % rows * stride;
        if (what == PUT) {
            if (!far_add(l, here, row)) return 0;
            continue;
        }
        if (!ready) {
            ready = rows * layers - i < at_once ? rows * layers - i : at_once;
            if (!(from = far_hear(l, ready * row))) return 0;
        }
        memcpy(here, from, row);
        from += row, ready--;
    }
    return 1;
}

static int far_ask_forms(struct far *l) {
    static const uint32_t ask[2] = {0, FORMS};
    const void *from = has_forms || !far_add(l, ask, sizeof ask) ? 0 : far_hear(l, sizeof forms);
    if (from) memcpy(forms, from, sizeof forms), has_forms = 1;
    return has_forms;
}

/* A whole message has been written. */
static int far_ended(struct far *l, struct talk *t) {
    uint32_t what = t->head.words[1];
    const uint32_t *w = t->head.words + 2;
    t->have = 0;
    if (what == PING) {
        static const uint32_t ready[2] = {0, PING};
        return far_keep(t, ready, sizeof ready);
    } else if (what == VERSION) {
        const uint32_t ready[3] = {1, VERSION, w[0] < 2 ? w[0] : 2};
        return far_fetch(l) && far_ask_forms(l) && far_keep(t, ready, sizeof ready);
    } else if (what == NEW2) {
        return far_new(l, w);
    } else if (what == DROP) {
        far_forget(l, far_find(l, w[0]));
    } else if (what == GET2 || what == PUT2) {
        return far_fetch(l) && far_move(l, what == GET2 ? GET : PUT, w);
    } else if (what == GET) {
        if (l->asked != t && !far_fetch(l)) return 0;
        l->asked = t, l->wait += t->head.words[12];
    } else if (what == CAPS || what == MORE_CAPS) {
        if (!far_fetch(l)) return 0;
        const uint32_t *size = far_hear(l, 8);
        if (!size) return 0;
        uint32_t more = size[0] - 1;
        if (more > 1 << 16 || !far_keep(t, size, 8)) return 0;
        l->asked = t, l->wait = more;
    } else if (what == WAIT) {
        /* Nothing has to wait: the server itself puts everything into its order. Mesa asks for a
           picture, then this, and reads this answer first: so it goes before what the server has. */
        static const uint32_t ready[3] = {1, WAIT, 0};
        return far_keep(t, ready, sizeof ready);
    } else if (what == COMMANDS) {
        return far_flush(l) && delta_host3d_submit();
    }
    return 1;
}

/* How long the beginning of a message is that is collected here, or 0 if it is none. */
static size_t far_head(const uint32_t *head) {
    switch (head[1]) {
    case GET: return head[0] == 11 ? 52 : 0;
    case PUT: return 52;
    /* Their length counts the data too, which is not sent. */
    case GET2:
    case PUT2: return 48;
    case DROP:
    case VERSION: return head[0] == 1 ? 12 : 0;
    case NEW2: return head[0] == 11 ? 52 : 0;
    default: return 8;
    }
}

static int far_take(struct far *l, const uint8_t *from, size_t count) {
    struct talk *t = far_talk(l);
    if (!t) return 0;
    uint32_t *head = t->head.words;
    while (count) {
        size_t need = t->have < 8 ? 8 : far_head(head);
        if (t->have < need) {
            size_t some = need - t->have < count ? need - t->have : count;
            memcpy(t->head.bytes + t->have, from, some);
            t->have += some, from += some, count -= some;
            if (t->have < need) return 1;
            need = far_head(head);
            if (!need) return 0;
            if (t->have < need) continue;
            t->body = head[1] == PUT ? head[12] : need > 8 ? 0 : head[1] == HELLO ? head[0] : (size_t)head[0] * 4;
            t->came = 0;
            if (t->body > MOST) return 0;
        }
        const uint8_t *rest = from;
        size_t some = t->body < count ? t->body : count;
        if (t->came || some < t->body) {
            if (t->came + some > t->room) {
                size_t room = t->came + some > 2 * t->room ? t->came + some : 2 * t->room;
                uint8_t *more = realloc(t->rest, room);
                if (!more) return 0;
                t->rest = more, t->room = room;
            }
            memcpy(t->rest + t->came, from, some);
            rest = t->rest;
        }
        t->came += some, t->body -= some, from += some, count -= some;
        if (t->body) return 1;
        /* Only whole messages go to the server. */
        if (head[1] != WAIT && head[1] < PING && !(far_add(l, head, need) && far_add(l, rest, t->came))) return 0;
        if (!far_ended(l, t)) return 0;
    }
    return 1;
}

static long far_give(struct far *l, void *to, size_t most) {
    struct talk *t = far_talk(l);
    size_t gave = 0;
    while (t && gave < most) {
        size_t some = t->size - t->at;
        const void *from = t->here + t->at;
        if (some > most - gave) some = most - gave;
        if (some) {
            t->at += some;
        } else {
            if (l->asked != t || !l->wait) break;
            some = l->wait < most - gave ? l->wait : most - gave;
            if (some > ROOM) some = ROOM;
            if (!(from = far_hear(l, some))) return -EPIPE;
            l->wait -= some;
        }
        memcpy((char *)to + gave, from, some);
        gave += some;
    }
    return (long)gave;
}

static struct far *far_open(void) {
    struct far *l = calloc(1, sizeof *l);
    if (l) l->number = ++far_number;
    return l;
}

static void far_close(struct far *l) {
    if (!l) return;
    uint32_t *to = delta_host3d_command(END, 1);
    if (to) *to = l->number, delta_host3d_submit();
    for (int i = 0; i < 64; i++)
        while (l->resources[i]) far_forget(l, &l->resources[i]);
    while (l->talks) {
        struct talk *t = l->talks;
        l->talks = t->next;
        free(t->here), free(t->rest), free(t);
    }
    free(l);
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
        links[i].far = far_known() ? far_open() : 0;
        links[i].link = server == 1 ? 0 : virgl_open();
        links[i].fd = fd;
        links[i].used = links[i].link || links[i].far;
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
    enum { READ, WRITE, READ_PARTS = 19, WRITE_PARTS, RECEIVE = 47 };
    switch (f->rax) {
    case READ_PARTS:
    case WRITE_PARTS: parts = (const struct iovec *)f->rsi, count = f->rdx; /* fall through */
    case READ:
    case WRITE:
    case RECEIVE: break;
    default: return 0;
    }
    /* Most calls are about something else, and do not wait until another thread has drawn. */
    if (find((int)f->rdi) < 0) return 0;
    /* A new descriptor needs the lock of all calls, which comes first as in `close_drawing`. */
    int makes = f->rax == RECEIVE;
    if (makes) lock_calls();
    pthread_mutex_lock(&lock);
    int i = find((int)f->rdi), writes = f->rax == WRITE || f->rax == WRITE_PARTS;
    if (i >= 0 && f->rax == RECEIVE) {
        *answer = links[i].far ? far_pass(links[i].far, (struct linux_message *)f->rsi) : -EINVAL;
        if (*answer > 0) *answer = 1;
    } else if (i >= 0) {
        struct virgl *link = links[i].link;
        struct far *far = links[i].far;
        *answer = writes && !link && !far ? -EPIPE : 0;
        for (long k = 0; (link || far) && k < count && *answer >= 0; k++) {
            void *at = parts[k].iov_base;
            size_t size = parts[k].iov_len;
            long some;
            if (writes) some = (far ? far_take(far, at, size) : virgl_take(link, at, size)) ? (long)size : -EPIPE;
            else some = far ? far_give(far, at, size) : (long)virgl_give(link, at, size);
            *answer = some < 0 ? some : *answer + some;
        }
    }
    pthread_mutex_unlock(&lock);
    if (makes) unlock_calls();
    return i >= 0;
}

int drawing_map(size_t length, int protection, int fd, long *answer) {
    if (!givens) return 0;
    pthread_mutex_lock(&lock);
    struct resource **place = find_given(fd), *r = place ? *place : 0;
    if (r) *answer = linux_mmap(0, length, protection, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (r && *answer > 0) {
        take_given(place);
        r->at = (uint8_t *)*answer;
        if (r->size > length) r->size = length;
    }
    pthread_mutex_unlock(&lock);
    return r != 0;
}

void close_drawing(int fd) {
    if (!drawing_used || (find(fd) < 0 && !givens)) return;
    pthread_mutex_lock(&lock);
    struct resource **place = find_given(fd);
    if (place) take_given(place);
    int i = find(fd);
    if (i >= 0) {
        virgl_close(links[i].link);
        far_close(links[i].far);
        links[i].link = 0, links[i].far = 0, links[i].used = 0;
    }
    pthread_mutex_unlock(&lock);
}

void drawing_forked(void) {
    if (!drawing_used) return;
    pthread_mutex_init(&lock, 0);
    is_child = 1, givens = 0;
    for (size_t i = 0; i < sizeof links / sizeof *links; i++) links[i].link = 0, links[i].far = 0;
}

#else

int drawing_known(void) { return 0; }
int drawing_far(void) { return 0; }
unsigned drawing_features(void) { return 0; }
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
