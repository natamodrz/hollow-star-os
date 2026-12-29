/* `/dev/snd`: one sound card with one output, as programs for Linux see it through ALSA. Written from
 * the layout of the structures that ALSA's library hands over, not from the Linux kernel.
 *
 * The card takes pairs of 16-bit samples; ALSA's library turns other formats and numbers of channels
 * into these. It could change the rate too, but then it often finds no size of the buffer that suits
 * both sides, so the card takes all rates. A thread of ours adds the outputs that the program has open
 * and gives them to `svc.audio` in small parts, a few of them ahead. Programs may also write into the
 * memory of the card (`mmap`). Recording is not there. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <pthread.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef __x86_64__

/* "File descriptor in bad state": our C library has no name for it. */
#define EBADFD 77

/* main.rs. Both return how many pairs `svc.audio` has played since it started, or an error. */
long linux_sound_clock(void);
long linux_sound_send(const int16_t *samples, size_t pairs);

enum {
    RATE = 48000, LEAST_RATE = 4000, MOST_RATE = 192000, CHANNELS = 2, PAIR = 4,
    PART = 1024, /* pairs that go to the server together (21.3 ms, exact 4 KiB page) */
    AHEAD = 7,   /* parts that wait there (~150 ms lead, at most 8) */
    SERVER = 3072, /* pairs that the server itself has prepared */
    STREAMS = 16, CONTROLS = 16,
    /* For other rates: how many pairs make a new one, and places between two of them. */
    TAPS = 32, PLACES_BETWEEN = 128,
};
enum state { OPEN, SETUP, PREPARED, RUNNING, XRUN, DRAINING, PAUSED };

static struct stream {
    int used, process, fd;
    volatile enum state state;
    int16_t *samples;
    /* Pairs: of the buffer, of one period, and of one second. */
    uint64_t size, period, rate;
    /* How far the next pair is between two of the program, in parts of `RATE`; the last ones of the
     * program, twice, so that they always lie in a row; and what each of them counts, in 1/32768. */
    uint64_t between;
    int newest;
    int16_t last[2 * TAPS * CHANNELS], shares[PLACES_BETWEEN][TAPS];
    /* What the program has written and what was played, both counted up to `boundary`. */
    volatile uint64_t written, played;
    uint64_t boundary, least, start, stop;
    int times, clock;
    /* Whether `poll` waits, for which the number in the descriptor is as large as it can be. */
    int full;
    /* Whether the program has the memory of `samples`, too. */
    int mapped;
    struct timespec started;
} streams[STREAMS];
static struct { int used, process, fd; } controls[CONTROLS];

/* Held only for short times, by the threads of the program and by ours. */
static volatile int busy;
/* Grows when an output starts, and the process with our thread. */
static volatile uint32_t starts;
static int player_of;
/* Pairs that the server still has to play. */
static volatile long waiting;

static void take(void) {
    while (__atomic_exchange_n(&busy, 1, __ATOMIC_ACQUIRE)) delta_call(THREAD_SLEEP, 1, 0, 0, 0);
}

static void give(void) {
    __atomic_store_n(&busy, 0, __ATOMIC_RELEASE);
}

static uint64_t filled(const struct stream *s) {
    return s->written >= s->played ? s->written - s->played : s->written + s->boundary - s->played;
}

static uint64_t room(const struct stream *s) {
    uint64_t used = filled(s);
    return used < s->size ? s->size - used : 0;
}

static uint64_t moved(const struct stream *s, uint64_t place, uint64_t by) {
    place += by;
    return place >= s->boundary ? place - s->boundary : place;
}

/* Lets `poll` report that the program can write, or not. Called with the lock. */
static void tell(struct stream *s) {
    int is_active = s->state == RUNNING || s->state == PREPARED || s->state == DRAINING || s->state == PAUSED;
    /* Before the start any room is enough: nobody would make more. */
    uint64_t enough = s->state == PREPARED ? 1 : s->least;
    int full = is_active && (room(s) < enough || s->state == DRAINING || s->state == PAUSED);
    if (full == s->full) return;
    uint64_t number = ~1ull;
    ssize_t n = full ? write(s->fd, &number, sizeof number) : read(s->fd, &number, sizeof number);
    if (n == sizeof number) s->full = full;
}

/* ---- Our thread ---- */

/* A low-pass filter (a sinc in a Blackman window) for the rate of the program. */
static void make_shares(struct stream *s) {
    double width = s->rate > RATE ? (double)RATE / s->rate : 1;
    for (int place = 0; place < PLACES_BETWEEN; place++) {
        double all[TAPS], sum = 0;
        for (int i = 0; i < TAPS; i++) {
            double x = i - TAPS / 2 + 1 - (double)place / PLACES_BETWEEN, w = x / (TAPS / 2) * M_PI;
            double wave = fabs(x) < 1e-9 ? width : sin(M_PI * x * width) / (M_PI * x);
            all[i] = fabs(w) >= M_PI ? 0 : wave * (0.42 + 0.5 * cos(w) + 0.08 * cos(2 * w));
            sum += all[i];
        }
        for (int i = 0; i < TAPS; i++) s->shares[place][i] = lrint(all[i] / sum * 32000);
    }
    memset(s->last, 0, sizeof s->last);
}

/* Adds one part of an output to `sum`. Called with the lock. */
static void add_part(struct stream *s, int32_t *sum) {
    uint64_t ready = filled(s), used = 0, at = s->played % s->size;
    for (int i = 0; i < PART && used < ready; i++) {
        if (s->rate == RATE) {
            sum[i * 2] += s->samples[at * 2];
            sum[i * 2 + 1] += s->samples[at * 2 + 1];
            used++;
            if (++at == s->size) at = 0;
            continue;
        }
        for (s->between += s->rate; s->between >= RATE; s->between -= RATE) {
            int16_t *to = &s->last[s->newest * 2];
            for (int side = 0; side < 2; side++)
                to[side] = to[side + TAPS * 2] = used < ready ? s->samples[at * 2 + side] : 0;
            s->newest = (s->newest + 1) % TAPS;
            used++;
            if (++at == s->size) at = 0;
        }
        const int16_t *share = s->shares[s->between * PLACES_BETWEEN / RATE];
        const int16_t *from = &s->last[s->newest * 2];
        int32_t left = 0, right = 0;
        for (int k = 0; k < TAPS; k++) left += from[k * 2] * share[k], right += from[k * 2 + 1] * share[k];
        sum[i * 2] += left >> 15;
        sum[i * 2 + 1] += right >> 15;
    }
    int is_over = used >= ready;
    if (is_over) used = ready;
    /* A program that never wants to stop hears silence, and goes on at the same speed. */
    int goes_on = s->state == RUNNING && s->stop >= s->boundary;
    s->played = moved(s, s->played, goes_on && is_over ? PART * s->rate / RATE : used);
    if (goes_on && is_over) s->written = s->played;
    if (s->state == DRAINING && is_over) s->state = SETUP;
    if (s->state == RUNNING && !goes_on && s->size - filled(s) >= s->stop) s->state = XRUN;
    tell(s);
}

static int mix(int16_t *out) {
    int32_t sum[PART * CHANNELS] = {0};
    int playing = 0;
    take();
    for (int i = 0; i < STREAMS; i++) {
        struct stream *s = &streams[i];
        if (!s->used || (s->state != RUNNING && s->state != DRAINING)) continue;
        add_part(s, sum);
        playing = 1;
    }
    give();
    for (int i = 0; i < PART * CHANNELS; i++)
        out[i] = sum[i] > 32767 ? 32767 : sum[i] < -32768 ? -32768 : sum[i];
    return playing;
}

static void *play(void *unused) {
    static const int16_t silence[PART * CHANNELS];
    static int16_t part[PART * CHANNELS];
    /* When the last part ends, on the clock of the server. */
    long end = 0;
    (void)unused;
    for (;;) {
        uint32_t seen = __atomic_load_n(&starts, __ATOMIC_ACQUIRE);
        int playing = 1;
        long now = linux_sound_clock();
        while (now >= 0 && playing && (waiting = end - now) <= (AHEAD - 1) * PART) {
            if (waiting <= 0) {
                /* Nothing is left. Short silence cushion before resuming live audio immediately. */
                end = now;
                for (int i = 0; i < 2; i++)
                    if (linux_sound_send(silence, PART) >= 0) end += PART;
            }
            if (!(playing = mix(part))) break;
            now = linux_sound_send(part, PART);
            if (now >= 0) end += PART;
        }
        if (playing) {
            /* Without a server the program still goes on, only without a sound. */
            if (now < 0) mix(part);
            delta_call(THREAD_SLEEP, now < 0 ? PART * 1000 / RATE : 5, 0, 0, 0);
        } else {
            delta_call(FOREIGN, FOREIGN_WAIT, (long)&starts, seen, -1);
        }
    }
}

/* Called with the lock. */
static int start(struct stream *s) {
    if (player_of != getpid()) {
        pthread_t thread;
        pthread_attr_t detached;
        pthread_attr_init(&detached);
        pthread_attr_setdetachstate(&detached, PTHREAD_CREATE_DETACHED);
        if (pthread_create(&thread, &detached, play, 0)) return -EAGAIN;
        player_of = getpid();
    }
    s->state = RUNNING;
    clock_gettime(s->clock ? CLOCK_MONOTONIC : CLOCK_REALTIME, &s->started);
    __atomic_add_fetch(&starts, 1, __ATOMIC_RELEASE);
    delta_call(FOREIGN, FOREIGN_WAKE, (long)&starts, 1, 0);
    return 0;
}

/* ---- What a buffer can be ---- */

struct interval {
    uint32_t min, max, bits;
};
enum { OPEN_MIN = 1, OPEN_MAX = 2, INTEGER = 4, EMPTY = 8 };
struct hw_params {
    uint32_t flags, masks[3][8], more_masks[5][8];
    struct interval intervals[12], more_intervals[9];
    uint32_t wanted, changed, info, bits, rate_number, rate_divider;
    uint64_t fifo;
    uint8_t rest[64];
};
_Static_assert(sizeof(struct hw_params) == 608, "struct snd_pcm_hw_params");
enum { ACCESS, FORMAT, SUBFORMAT };
enum {
    SAMPLE_BITS, FRAME_BITS, CHANNEL_COUNT, RATES, PERIOD_TIME, PERIOD_SIZE, PERIOD_BYTES, PERIODS,
    BUFFER_TIME, BUFFER_SIZE, BUFFER_BYTES,
};
/* From the least to the most, both included. */
struct range {
    uint64_t least, most;
};

static void narrow(struct range *r, uint64_t least, uint64_t most) {
    if (r->least < least) r->least = least;
    if (r->most > most) r->most = most;
}

static int is_empty(struct range r) {
    return r.least > r.most;
}

/* Keeps of `r` what the interval allows, which counts `parts` for each of `r`. */
static void allow(struct range *r, const struct interval *i, uint64_t parts) {
    uint64_t least = i->min / parts + (i->min % parts || (i->bits & OPEN_MIN)), most = i->max / parts;
    if (most && i->max % parts == 0 && (i->bits & OPEN_MAX)) most--;
    narrow(r, least, most);
}

static struct interval interval_of(struct range r, uint64_t parts) {
    return (struct interval){r.least * parts, r.most * parts, INTEGER};
}

#define SECOND 1000000ull

/* The same for a time in microseconds, during which `r` pairs are played. */
static void allow_time(struct range *r, const struct interval *i, struct range *rate) {
    uint64_t low = i->min * rate->least, high = i->max * rate->most;
    uint64_t least = low / SECOND + (low % SECOND || (i->bits & OPEN_MIN)), most = high / SECOND;
    if (most && high % SECOND == 0 && (i->bits & OPEN_MAX)) most--;
    narrow(r, least, most);
    if (is_empty(*r)) return;
    if (i->max) narrow(rate, (r->least * SECOND + i->max - 1) / i->max, MOST_RATE);
    if (i->min) narrow(rate, 0, r->most * SECOND / i->min);
}

/* A time between two whole numbers lies in an open interval. */
static struct interval time_of(struct range r, struct range rate) {
    uint64_t low = r.least * SECOND, high = r.most * SECOND;
    struct interval i = {low / rate.most, (high + rate.least - 1) / rate.least, 0};
    if (low % rate.most) i.bits |= OPEN_MIN;
    if (high % rate.least) i.bits |= OPEN_MAX;
    return i;
}

/* `count` periods make a buffer. It need not be a whole number, for the card does not know periods:
 * asking for one would leave programs with another rate no size that suits both. */
static int fit(struct range *period, const struct range *count, struct range *buffer) {
    if (is_empty(*period) || is_empty(*count) || is_empty(*buffer)) return 0;
    narrow(buffer, period->least * count->least, period->most * count->most);
    narrow(period, (buffer->least + count->most - 1) / count->most, buffer->most / count->least);
    return !is_empty(*period) && !is_empty(*buffer);
}

/* Whether QEMU computes every instruction of the processor, which is slow and not steady. */
static int is_emulated(void) {
    static int known;
    if (!known) {
        uint32_t a = 0x40000000, b, c = 0, d;
        __asm__("cpuid" : "+a"(a), "=b"(b), "+c"(c), "=d"(d));
        known = b == 0x54474354 && c == 0x43544743 && d == 0x47435447 ? 2 : 1; /* TCGTCGTCGTCG */
    }
    return known == 2;
}

/* Leaves in `p` only what the card can do. With `choose`, one possibility: short periods, a long
 * buffer. */
static int refine(struct hw_params *p, int choose, struct range *period, struct range *buffer,
                  struct range *rate) {
    enum { WRITES = 1 << 3 | 1 << 0, S16 = 1 << 2, STANDARD = 1 };
    enum { MMAP = 1, VALID = 2, PAIRS = 0x100, PARTS = 0x10000, PAUSES = 0x80000 };
    enum { NO_CONVERSION = 1 };
    static const uint32_t masks[] = {WRITES, S16, STANDARD};
    static const uint32_t fixed[] = {16, 16 * CHANNELS, CHANNELS};
    /* In microseconds. Shorter buffers would run empty on a busy computer, or an emulated one. */
    static const struct interval period_time = {10000, 350000, 0};
    const struct interval buffer_time = {is_emulated() ? 250000 : 120000, 1400000, 0};
    struct hw_params old = *p;
    for (int i = 0; i < 3; i++) {
        uint32_t left = p->masks[i][0] & masks[i];
        memset(p->masks[i], 0, sizeof p->masks[i]);
        if (!left) return -EINVAL;
        if (choose) left &= -left;
        p->masks[i][0] = left;
    }
    const struct interval *all = p->intervals;
    for (int i = 0; i <= BUFFER_BYTES; i++)
        if (all[i].bits & EMPTY) return -EINVAL;
    for (int i = 0; i < 3; i++) {
        struct range one = {fixed[i], fixed[i]};
        allow(&one, &all[i], 1);
        if (is_empty(one)) return -EINVAL;
        p->intervals[i] = interval_of(one, 1);
    }
    struct range count = {2, 128};
    *rate = (struct range){LEAST_RATE, MOST_RATE};
    *period = *buffer = (struct range){16, 1 << 18};
    allow(rate, &all[RATES], 1);
    /* A program that wants no conversion hears from us what the system plays, if it can take that. */
    if (p->flags & NO_CONVERSION && rate->least <= RATE && rate->most >= RATE) rate->least = rate->most = RATE;
    allow(period, &all[PERIOD_SIZE], 1);
    allow(period, &all[PERIOD_BYTES], PAIR);
    /* These need not be whole, so there is something between an open end and the next number. */
    narrow(&count, all[PERIODS].min, all[PERIODS].max);
    allow(buffer, &all[BUFFER_SIZE], 1);
    allow(buffer, &all[BUFFER_BYTES], PAIR);
    /* Every step can only make them smaller. With `choose`, one is fixed after the other. */
    for (int step = 0; step < 4; step++) {
        if (choose && step == 1) rate->most = rate->least;
        if (choose && step == 2) period->most = period->least;
        if (choose && step == 3) buffer->least = buffer->most;
        for (int i = 0; i < 4; i++) {
            if (is_empty(*rate) || is_empty(*period) || is_empty(*buffer)) return -EINVAL;
            allow_time(period, &period_time, rate);
            allow_time(period, &all[PERIOD_TIME], rate);
            allow_time(buffer, &buffer_time, rate);
            allow_time(buffer, &all[BUFFER_TIME], rate);
            if (is_empty(*rate) || !fit(period, &count, buffer)) return -EINVAL;
        }
    }
    struct interval periods = {buffer->least / period->most, buffer->most / period->least, 0};
    if (buffer->least % period->most) periods.bits |= OPEN_MIN;
    if (buffer->most % period->least) periods.max++, periods.bits |= OPEN_MAX;
    /* An answer is never wider than the question. */
    const struct interval *asked = &old.intervals[PERIODS];
    if (asked->min >= periods.min && !(asked->min == periods.min && periods.bits & OPEN_MIN))
        periods.min = asked->min, periods.bits = (periods.bits & ~OPEN_MIN) | (asked->bits & OPEN_MIN);
    if (asked->max <= periods.max && !(asked->max == periods.max && periods.bits & OPEN_MAX))
        periods.max = asked->max, periods.bits = (periods.bits & ~OPEN_MAX) | (asked->bits & OPEN_MAX);
    if (periods.min < count.least) periods.min = count.least, periods.bits &= ~OPEN_MIN;
    p->intervals[RATES] = interval_of(*rate, 1);
    p->intervals[PERIOD_TIME] = time_of(*period, *rate);
    p->intervals[PERIOD_SIZE] = interval_of(*period, 1);
    p->intervals[PERIOD_BYTES] = interval_of(*period, PAIR);
    p->intervals[PERIODS] = periods;
    p->intervals[BUFFER_TIME] = time_of(*buffer, *rate);
    p->intervals[BUFFER_SIZE] = interval_of(*buffer, 1);
    p->intervals[BUFFER_BYTES] = interval_of(*buffer, PAIR);
    p->changed = 0;
    for (int i = 0; i < 3; i++)
        if (memcmp(old.masks[i], p->masks[i], sizeof p->masks[i])) p->changed |= 1u << i;
    for (int i = 0; i <= BUFFER_BYTES; i++)
        if (memcmp(&old.intervals[i], &p->intervals[i], sizeof *p->intervals)) p->changed |= 1u << (8 + i);
    p->wanted = 0;
    p->info = MMAP | VALID | PAIRS | PARTS | PAUSES;
    p->bits = 16;
    p->rate_number = rate->least, p->rate_divider = 1;
    p->fifo = 0;
    return 0;
}

/* ---- What programs ask ---- */

struct sw_params {
    int32_t times;
    uint32_t period_step, sleep_min;
    uint64_t least, align, start, stop, silence_from, silence_size, boundary;
    uint32_t version, clock;
    uint8_t rest[56];
};
_Static_assert(sizeof(struct sw_params) == 136, "struct snd_pcm_sw_params");

struct status {
    int32_t state, pad;
    struct timespec started, now;
    uint64_t written, played;
    int64_t delay;
    uint64_t room, most_room, over;
    int32_t suspended;
    uint32_t sound_time_kind;
    struct timespec sound_time, driver_time;
    uint32_t exactness;
    uint8_t rest[20];
};
_Static_assert(sizeof(struct status) == 152, "struct snd_pcm_status");

struct places {
    uint32_t flags, pad;
    union {
        struct {
            int32_t state, pad;
            uint64_t played;
            struct timespec now;
            int32_t suspended, pad2;
            struct timespec sound_time;
        } is;
        uint8_t room[64];
    };
    union {
        struct {
            uint64_t written, least;
        } of;
        uint8_t room2[64];
    };
};
_Static_assert(sizeof(struct places) == 136, "struct snd_pcm_sync_ptr");

struct pcm_info {
    uint32_t device, part;
    int32_t direction, card;
    char id[64], name[80], part_name[32];
    int32_t class, part_class;
    uint32_t parts, free_parts;
    uint8_t rest[80];
};
_Static_assert(sizeof(struct pcm_info) == 288, "struct snd_pcm_info");

struct card_info {
    int32_t card, pad;
    char id[16], driver[16], name[32], long_name[80], reserved[16], mixer[80], parts[128];
};
_Static_assert(sizeof(struct card_info) == 376, "struct snd_ctl_card_info");

static void tell_pcm(struct pcm_info *info) {
    struct pcm_info all = {.parts = STREAMS, .free_parts = STREAMS};
    strcpy(all.id, "Hollow Star");
    strcpy(all.name, "Hollow Star");
    strcpy(all.part_name, "subdevice #0");
    *info = all;
}

static struct timespec now_of(const struct stream *s) {
    struct timespec now;
    clock_gettime(s->clock ? CLOCK_MONOTONIC : CLOCK_REALTIME, &now);
    return now;
}

/* How long a pair that is written now waits, in pairs. */
static long delay_of(const struct stream *s) {
    if (s->state != RUNNING && s->state != DRAINING) return filled(s);
    return filled(s) + ((waiting > 0 ? waiting : 0) + SERVER) * (long)s->rate / RATE;
}

/* Waits a little without the locks. */
static void rest_a_moment(void) {
    int locked = threads_used;
    give();
    if (locked) unlock_calls();
    delta_call(THREAD_SLEEP, 4, 0, 0, 0);
    if (locked) lock_calls();
    take();
}

static int waits_not(int fd) {
    int flags = fcntl(fd, F_GETFL);
    return flags >= 0 && flags & O_NONBLOCK;
}

/* The program may close the output in another thread while this one waits. */
static long write_pairs(struct stream *s, const int16_t *from, uint64_t count) {
    uint64_t done = 0;
    int never_waits = waits_not(s->fd), fd = s->fd;
    while (done < count) {
        if (!s->used || s->fd != fd) return done ? (long)done : -EBADF;
        if (s->state == XRUN) return done ? (long)done : -EPIPE;
        if (s->state != PREPARED && s->state != RUNNING && s->state != PAUSED)
            return done ? (long)done : -EBADFD;
        uint64_t part = room(s), at = s->written % s->size;
        if (!part) {
            if (s->state == PREPARED) {
                /* It would wait forever. */
                int error = start(s);
                if (error) return done ? (long)done : error;
            }
            if (never_waits) break;
            rest_a_moment();
            continue;
        }
        if (part > count - done) part = count - done;
        if (part > s->size - at) part = s->size - at;
        memcpy(s->samples + at * CHANNELS, from + done * CHANNELS, part * PAIR);
        s->written = moved(s, s->written, part);
        done += part;
        if (s->state == PREPARED && filled(s) >= s->start) {
            int error = start(s);
            if (error) return error;
        }
        tell(s);
    }
    return done || !count ? (long)done : -EAGAIN;
}

static long drain(struct stream *s) {
    int fd = s->fd;
    if (s->state == PREPARED && filled(s)) {
        int error = start(s);
        if (error) return error;
    }
    if (s->state == PAUSED) s->state = RUNNING;
    if (s->state == RUNNING) s->state = filled(s) ? DRAINING : SETUP;
    if (s->state == PREPARED) s->state = SETUP;
    tell(s);
    if (s->state == DRAINING && waits_not(s->fd)) return -EAGAIN;
    while (s->used && s->fd == fd && s->state == DRAINING) rest_a_moment();
    /* The server still has the end of it. */
    for (int left = waiting + SERVER; s->used && s->fd == fd && s->state == SETUP && left > 0; left -= 4 * RATE / 1000)
        rest_a_moment();
    return 0;
}

/* What the program still has mapped stays until it says `munmap`. */
static void drop_samples(struct stream *s) {
    if (s->samples && !s->mapped) linux_munmap((uintptr_t)s->samples, s->size * PAIR);
    s->samples = 0;
    s->mapped = 0;
}

static void empty(struct stream *s) {
    s->written = s->played = s->between = 0;
}

static long pcm_call(struct stream *s, unsigned request, void *argument) {
    enum {
        VERSION, INFO, TIMES, CLOCK, OWN_VERSION, REFINE = 0x10, PARAMS, FREE, SW_PARAMS, STATUS = 0x20,
        DELAY, SYNC, PLACES, STATUS_MORE, CHANNEL = 0x32, PREPARE = 0x40, RESET, START, DROP, DRAIN, PAUSE, REWIND, RESUME,
        STOP, FORWARD, WRITE_PAIRS = 0x50,
    };
    struct { int64_t done; const int16_t *from; uint64_t count; } *transfer = argument;
    struct sw_params *sw = argument;
    struct range period, buffer, rate;
    int is_ready = s->state != OPEN && s->state != SETUP;
    switch (request) {
    case VERSION: *(int *)argument = 2 << 16 | 17; return 0;
    case INFO: tell_pcm(argument); return 0;
    case TIMES:
    case OWN_VERSION: return 0;
    case CLOCK: s->clock = *(int *)argument != 0; return 0;
    case REFINE: return refine(argument, 0, &period, &buffer, &rate);
    case PARAMS: {
        if (is_ready && s->state != PREPARED && s->state != XRUN) return -EBADFD;
        int error = refine(argument, 1, &period, &buffer, &rate);
        if (error) return error;
        long samples = linux_mmap(0, buffer.most * PAIR, PROT_READ | PROT_WRITE,
                                  MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (samples < 0 && samples > -(long)PAGE) return samples;
        drop_samples(s);
        s->samples = (int16_t *)samples, s->size = buffer.most, s->period = period.most, s->rate = rate.most;
        s->boundary = s->size;
        while (s->boundary * 2 <= INT64_MAX - s->size) s->boundary *= 2;
        if (s->rate != RATE) make_shares(s);
        s->least = s->period, s->start = 1, s->stop = s->size;
        empty(s);
        s->state = SETUP;
        tell(s);
        return 0;
    }
    case FREE:
        if (s->state == RUNNING || s->state == DRAINING || s->state == PAUSED) return -EBADFD;
        drop_samples(s);
        s->state = OPEN;
        tell(s);
        return 0;
    }
    /* The library asks for the state before it has said anything about the buffer. */
    if (s->state == OPEN && request != PLACES && request != STATUS && request != STATUS_MORE)
        return -EBADFD;
    switch (request) {
    case SW_PARAMS:
        if (!sw->least) return -EINVAL;
        s->times = sw->times, s->least = sw->least, s->start = sw->start, s->stop = sw->stop;
        if (sw->version >= (2 << 16 | 12)) s->clock = sw->clock != 0;
        sw->boundary = s->boundary;
        tell(s);
        return 0;
    case STATUS:
    case STATUS_MORE: {
        struct status all = {.state = s->state, .started = s->started, .now = now_of(s),
                             .written = s->written, .played = s->played, .delay = delay_of(s),
                             .room = room(s), .most_room = room(s)};
        *(struct status *)argument = all;
        return 0;
    }
    case CHANNEL: {
        struct { uint32_t number; int64_t place; uint32_t first, step; } *channel = argument;
        if (channel->number >= CHANNELS) return -EINVAL;
        channel->place = 0, channel->first = channel->number * 16, channel->step = PAIR * 8;
        return 0;
    }
    case DELAY:
        if (s->state == XRUN) return -EPIPE;
        *(int64_t *)argument = delay_of(s);
        return 0;
    case SYNC: return s->state == XRUN ? -EPIPE : 0;
    case PLACES: {
        /* The bits tell what the program wants to know; the others it has changed. */
        enum { KNOW_WRITTEN = 2, KNOW_LEAST = 4 };
        struct places *places = argument;
        if (!(places->flags & KNOW_WRITTEN) && places->of.written < s->boundary)
            s->written = places->of.written;
        if (!(places->flags & KNOW_LEAST) && places->of.least) s->least = places->of.least;
        tell(s);
        memset(&places->is, 0, sizeof places->is);
        places->is.state = s->state;
        places->is.played = s->played;
        places->is.now = now_of(s);
        places->of.written = s->written, places->of.least = s->least;
        return 0;
    }
    case PREPARE:
        if (s->state == RUNNING || s->state == DRAINING) return -EBUSY;
        empty(s);
        s->state = PREPARED;
        tell(s);
        return 0;
    case RESET:
        s->written = s->played;
        tell(s);
        return 0;
    case START: {
        if (s->state != PREPARED) return -EBADFD;
        if (!filled(s)) return -EPIPE;
        int error = start(s);
        tell(s);
        return error;
    }
    case DROP:
        s->state = SETUP;
        empty(s);
        tell(s);
        return 0;
    case DRAIN: return drain(s);
    case PAUSE:
        if (s->state != ((long)argument ? RUNNING : PAUSED)) return -EBADFD;
        if (argument) s->state = PAUSED;
        else if (start(s)) return -EAGAIN;
        tell(s);
        return 0;
    case RESUME: return -ENOSYS;
    case STOP:
        if (s->state == RUNNING) s->state = XRUN;
        tell(s);
        return 0;
    case REWIND:
    case FORWARD: {
        uint64_t *by = argument, most = request == REWIND ? filled(s) : room(s);
        if (!is_ready) return -EBADFD;
        if (s->state == XRUN) return -EPIPE;
        if (*by > most) *by = most;
        s->written = moved(s, s->written, request == REWIND ? s->boundary - *by : *by);
        tell(s);
        return 0;
    }
    case WRITE_PAIRS: {
        long done = write_pairs(s, transfer->from, transfer->count);
        transfer->done = done < 0 ? 0 : done;
        return done < 0 ? done : 0;
    }
    }
    return -ENOTTY;
}

static long control_call(unsigned request, void *argument) {
    enum {
        VERSION, CARD, LIST = 0x10, EVENTS = 0x16, NEXT_HARDWARE = 0x20, NEXT_PCM = 0x30, PCM, CHOOSE_PART,
        NEXT_MIDI = 0x40, NEXT_MIDI2 = 0x43, POWER = 0xD1,
    };
    int *number = argument;
    switch (request) {
    case VERSION: *number = 2 << 16 | 8; return 0;
    case CARD: {
        struct card_info all = {0};
        strcpy(all.id, "HollowStar");
        strcpy(all.driver, "HollowStar");
        strcpy(all.name, "Hollow Star");
        strcpy(all.long_name, "Hollow Star OS");
        strcpy(all.mixer, "Hollow Star");
        *(struct card_info *)argument = all;
        return 0;
    }
    case LIST: {
        /* No volume of its own: the one of the system is for all programs. */
        uint32_t *list = argument;
        list[2] = list[3] = 0;
        return 0;
    }
    case EVENTS:
    case CHOOSE_PART: return 0;
    case NEXT_PCM: *number = *number < 0 ? 0 : -1; return 0;
    case NEXT_HARDWARE:
    case NEXT_MIDI:
    case NEXT_MIDI2: *number = -1; return 0;
    case POWER: *number = 0; return 0;
    case PCM: {
        const struct pcm_info *wanted = argument;
        if (wanted->device || wanted->direction) return -ENOENT;
        if (wanted->part >= STREAMS) return -ENXIO;
        tell_pcm(argument);
        return 0;
    }
    }
    return -ENOTTY;
}

/* ---- Files ---- */

enum { NO_SOUND, SOUND_FOLDER, SOUND_CONTROL, SOUND_OUTPUT };

static int kind_of(const char *path) {
    static const char *const names[] = {"/dev/snd", "/dev/snd/controlC0", "/dev/snd/pcmC0D0p"};
    if ((uintptr_t)path < PAGE || (uintptr_t)path >= WIDE_END || strncmp(path, "/dev/snd", 8))
        return NO_SOUND;
    for (int i = 0; i < 3; i++)
        if (!strcmp(path, names[i])) return linux_sound_clock() >= 0 ? i + 1 : NO_SOUND;
    return NO_SOUND;
}

int is_sound(const char *path) {
    return kind_of(path) != NO_SOUND;
}

int sound_stat(const char *path, struct stat *info) {
    enum { MAJOR = 116 };
    int kind = kind_of(path);
    if (!kind) return 0;
    *info = (struct stat){0};
    info->st_mode = kind == SOUND_FOLDER ? S_IFDIR | 0755 : S_IFCHR | 0666;
    info->st_nlink = 1;
    info->st_ino = 0x5EAD00 + kind;
    info->st_blksize = PAGE;
    if (kind != SOUND_FOLDER) info->st_rdev = MAJOR << 8 | (kind == SOUND_OUTPUT ? 16 : 0);
    return 1;
}

/* Firefox asks for the most channels with settings that it has not filled in completely. What lies on
 * its stack there, left by the sound library, decides whether it plays at all. The memory below a stack
 * may change in every system call, so a thread that opened the card finds zeros there when it has waited
 * for work. This reaches only as far down as its stack was when it opened the card. */
int sound_used;

void tidy_stack(const struct frame *frame, long number) {
    enum { POLL = 7, RECEIVE = 47, WAIT = 232, OPEN_AT = 257, WAIT_MASKED = 281 };
    enum { PLACES = 8, RED_ZONE = 128, MOST = 1 << 16 };
    static uint64_t opened[PLACES];
    static unsigned next;
    if (number == OPEN_AT && (long)frame->rax >= 0 && is_sound((const char *)frame->rsi)) {
        for (int i = 0; i < PLACES; i++)
            if (opened[i] == frame->rsp) return;
        opened[__atomic_fetch_add(&next, 1, __ATOMIC_RELAXED) % PLACES] = frame->rsp;
    }
    if (number != POLL && number != RECEIVE && number != WAIT && number != WAIT_MASKED) return;
    for (int i = 0; i < PLACES; i++) {
        uint64_t from = opened[i], to = frame->rsp - RED_ZONE;
        if (from && from < to && to - from < MOST) memset((void *)from, 0, to - from);
    }
}

long open_sound(const char *path, int flags) {
    int kind = kind_of(path), more = flags & O_CLOEXEC ? EFD_CLOEXEC : 0;
    if (kind == SOUND_FOLDER) return -EACCES;
    sound_used = 1;
    if (kind == SOUND_CONTROL) {
        for (int i = 0; i < CONTROLS; i++) {
            if (controls[i].used) continue;
            int fd = eventfd(0, more | (flags & O_NONBLOCK ? EFD_NONBLOCK : 0));
            if (fd < 0) return result(-1);
            controls[i].fd = fd, controls[i].process = getpid(), controls[i].used = 1;
            return fd;
        }
        return -EBUSY;
    }
    for (int i = 0; i < STREAMS; i++) {
        struct stream *s = &streams[i];
        if (s->used) continue;
        int fd = eventfd(0, more | (flags & O_NONBLOCK ? EFD_NONBLOCK : 0));
        if (fd < 0) return result(-1);
        take();
        *s = (struct stream){.used = 1, .process = getpid(), .fd = fd};
        give();
        return fd;
    }
    return -EBUSY;
}

void close_sound(int fd) {
    for (int i = 0; i < CONTROLS; i++)
        if (controls[i].used && controls[i].fd == fd) controls[i].used = 0;
    for (int i = 0; i < STREAMS; i++) {
        struct stream *s = &streams[i];
        if (!s->used || s->fd != fd) continue;
        take();
        s->used = 0;
        drop_samples(s);
        give();
    }
}

long sound_mmap(int fd, size_t length, long offset, int *known) {
    for (int i = 0; i < STREAMS; i++) {
        struct stream *s = &streams[i];
        if (!s->used || s->fd != fd) continue;
        *known = 1;
        /* The places are not to be had this way, then the library asks for them. */
        if (offset || !s->samples || length > PAGE_UP(s->size * PAIR)) return -ENXIO;
        s->mapped = 1;
        return (long)s->samples;
    }
    *known = 0;
    return 0;
}

int sound_munmap(uintptr_t at) {
    for (int i = 0; i < STREAMS; i++) {
        struct stream *s = &streams[i];
        if (!s->used || !s->mapped || (uintptr_t)s->samples != at) continue;
        s->mapped = 0;
        return 1;
    }
    return 0;
}

/* In the child of `fork`, which has not our thread: it can open the card again. */
void sound_forked(void) {
    busy = 0;
    for (int i = 0; i < CONTROLS; i++) controls[i].used = 0;
    for (int i = 0; i < STREAMS; i++) streams[i].used = 0;
}

long sound_ioctl(int fd, unsigned long request, void *argument, int *known) {
    unsigned kind = request >> 8 & 0xFF, number = request & 0xFF;
    *known = 1;
    for (int i = 0; kind == 'U' && i < CONTROLS; i++)
        if (controls[i].used && controls[i].fd == fd) return control_call(number, argument);
    for (int i = 0; kind == 'A' && i < STREAMS; i++) {
        if (!streams[i].used || streams[i].fd != fd) continue;
        take();
        long done = pcm_call(&streams[i], number, argument);
        give();
        return done;
    }
    *known = 0;
    return 0;
}

#endif
