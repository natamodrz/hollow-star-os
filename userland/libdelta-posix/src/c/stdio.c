/* printf and FILE, for C programs (libdelta-posix). The bytes go through read and write, so the
 * Rust part decides where they end up.
 *
 * Each FILE has a buffer, for what was read ahead or for what is not written yet. Output waits there
 * until the buffer is full, and for a connection until the end of a line. The terminal gets its text
 * at once, and so does stderr. As on other systems, what still waits is written by fflush, fclose and
 * exit, but not by _exit or when a signal ends the program. */
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "float-text.h"

#define SIZE 4096
/* So many bytes fit before what was read, for ungetc. */
#define UNGET 8
/* As the file needs it (__delta_buffering). */
#define AUTOMATIC (-1)

struct FILE {
    int fd;
    int error;
    int eof;
    /* _IOFBF, _IOLBF or _IONBF as setvbuf wants it, or AUTOMATIC. */
    int mode;
    /* The buffer: bytes from `start` to `end` were read ahead, or with `writing` still wait. */
    unsigned char *bytes;
    size_t size, start, end;
    int writing;
    /* The mode of what waits there. */
    int now;
    /* When there is no memory for a buffer. */
    unsigned char small[UNGET + 8];
    /* Of open_memstream, or null. */
    struct memory *memory;
    /* The thread that uses it, and how often it has locked it. */
    unsigned long owner;
    int depth;
    /* All files of fopen and fdopen. */
    struct FILE *next;
};

/* Text that grows in memory, and where the program wants to find it. */
struct memory {
    char **out;
    size_t *len;
    char *data;
    size_t used, room;
};

static FILE files[3] = {
    {.fd = 0, .mode = AUTOMATIC},
    {.fd = 1, .mode = AUTOMATIC},
    {.fd = 2, .mode = _IONBF},
};
FILE *stdin = &files[0], *stdout = &files[1], *stderr = &files[2];

/* The list of the others, and the lock around it. */
static FILE *opened;
static FILE list = {.fd = -1};

/* pthread.rs: whether the program has made threads. */
extern int __delta_threads;
/* files.rs */
int __delta_buffering(int fd);
void __delta_flush_terminal(void);

/* Tries `rounds` times, or for ever with 0. The thread that has the lock may take it again. */
static int lock_within(FILE *file, int rounds) {
    if (!__atomic_load_n(&__delta_threads, __ATOMIC_RELAXED)) return 1;
    unsigned long me = pthread_self(), nobody = 0;
    if (__atomic_load_n(&file->owner, __ATOMIC_RELAXED) != me) {
        for (int round = 1; !__atomic_compare_exchange_n(&file->owner, &nobody, me, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED); round++) {
            if (round == rounds) return 0;
            nobody = 0;
            if (round < 1000) sched_yield();
            else usleep(1000), round = 1000;
        }
    }
    file->depth++;
    return 1;
}

static void lock(FILE *file) { lock_within(file, 0); }

static void unlock(FILE *file) {
    /* Without threads nothing was locked. */
    if (file->depth && --file->depth == 0) __atomic_store_n(&file->owner, 0, __ATOMIC_RELEASE);
}

/* In the copy after fork, where the other threads are not. */
void __delta_streams_forked(void) {
    list.owner = list.depth = 0;
    for (int i = 0; i < 3; i++) files[i].owner = files[i].depth = 0;
    for (FILE *file = opened; file; file = file->next) file->owner = file->depth = 0;
}

static FILE *new_file(int fd, struct memory *memory) {
    FILE *file = calloc(1, sizeof(FILE));
    if (!file) {
        errno = ENOMEM;
        return NULL;
    }
    file->fd = fd;
    file->mode = AUTOMATIC;
    file->memory = memory;
    lock(&list);
    file->next = opened;
    opened = file;
    unlock(&list);
    return file;
}

static void drop_file(FILE *file) {
    if (file->bytes != file->small) free(file->bytes);
    file->bytes = NULL;
    file->start = file->end = 0;
    file->writing = 0;
    if (file >= files && file < files + 3) return;
    lock(&list);
    FILE **place = &opened;
    while (*place && *place != file) place = &(*place)->next;
    if (*place) *place = file->next;
    unlock(&list);
    free(file);
}

/* Makes the buffer, the first time. */
static void prepare(FILE *file) {
    if (file->bytes) return;
    file->bytes = malloc(UNGET + SIZE);
    file->size = SIZE;
    if (!file->bytes) {
        file->bytes = file->small;
        file->size = sizeof file->small - UNGET;
    }
    file->start = file->end = UNGET;
}

static int mode_of(FILE *file) {
    if (file->mode == _IOFBF || file->mode == _IONBF) return file->mode;
    int own = __delta_buffering(file->fd);
    return file->mode == AUTOMATIC || own == _IONBF ? own : file->mode;
}

/* Writes what waits. After a signal, or when the other end takes no more now, the rest still waits;
 * after other errors it is gone. */
static int flush(FILE *file) {
    if (!file->writing) return 0;
    while (file->start < file->end) {
        ssize_t written = write(file->fd, file->bytes + file->start, file->end - file->start);
        if (written > 0) {
            file->start += (size_t)written;
            continue;
        }
        file->error = 1;
        if (written < 0 && (errno == EINTR || errno == EAGAIN)) {
            memmove(file->bytes, file->bytes + file->start, file->end - file->start);
            file->end -= file->start;
        } else {
            file->end = 0;
        }
        file->start = 0;
        return EOF;
    }
    file->start = file->end = 0;
    return 0;
}

/* The place in the file moves back to where the program is, before what was read ahead. A pipe has no
 * place, so there it stays in the buffer. */
static int give_back(FILE *file) {
    if (file->writing || file->start == file->end) return 0;
    int error = errno;
    off_t ahead = (off_t)(file->end - file->start);
    if (lseek(file->fd, -ahead, SEEK_CUR) < 0) {
        errno = error;
        return EOF;
    }
    file->start = file->end = UNGET;
    return 0;
}

/* Writes past the buffer. */
static size_t write_through(FILE *file, const unsigned char *data, size_t len) {
    size_t done = 0;
    while (done < len) {
        ssize_t written = write(file->fd, data + done, len - done);
        if (written <= 0) {
            file->error = 1;
            break;
        }
        done += (size_t)written;
    }
    return done;
}

static size_t put_in_memory(struct memory *memory, const void *data, size_t len) {
    if (len >= memory->room - memory->used) {
        size_t room = memory->room;
        while (room - memory->used <= len) {
            if (room > (size_t)-1 / 2) return errno = ENOMEM, 0;
            room *= 2;
        }
        char *more = realloc(memory->data, room);
        if (!more) return errno = ENOMEM, 0;
        memory->data = more;
        memory->room = room;
    }
    memcpy(memory->data + memory->used, data, len);
    memory->used += len;
    memory->data[memory->used] = 0;
    return len;
}

/* All output comes here. Returns how many bytes were taken; fewer than `len` after an error. */
static size_t put(FILE *file, const void *data, size_t len) {
    if (file->memory) {
        size_t taken = put_in_memory(file->memory, data, len);
        if (taken < len) file->error = 1;
        return taken;
    }
    if (!file->writing) {
        /* What was read ahead from a connection is still wanted. */
        if (give_back(file)) return write_through(file, data, len);
        file->start = file->end = 0;
        file->writing = 1;
    }
    if (file->end == 0) file->now = mode_of(file);
    /* Much is written straight from where it is, after what came before. */
    if (file->now == _IONBF || len >= SIZE) return flush(file) ? 0 : write_through(file, data, len);
    if (!file->bytes) {
        prepare(file);
        file->start = file->end = 0;
    }
    if (len > file->size) return flush(file) ? 0 : write_through(file, data, len);
    size_t end = file->end;
    if (len > file->size - end) {
        if (flush(file) && !file->end) return 0;
        end = file->end;
        /* Something may still wait there. */
        if (len > file->size - end) len = file->size - end;
    }
    memcpy(file->bytes + end, data, len);
    file->end = end + len;
    if (file->now == _IOLBF && memchr(data, '\n', len) && flush(file) && !file->end) return 0;
    return len;
}

static void show(struct memory *memory) {
    *memory->out = memory->data;
    *memory->len = memory->used;
}

/* Where formatted text goes: into memory, or into a file, in pieces. */
struct sink {
    char *out;
    size_t size;
    size_t len;
    FILE *file;
    int failed;
    size_t waiting;
    char piece[256];
};

static void spill(struct sink *sink) {
    if (sink->waiting && put(sink->file, sink->piece, sink->waiting) < sink->waiting) sink->failed = 1;
    sink->waiting = 0;
}

static void emit(struct sink *sink, char c) {
    if (sink->file) {
        if (sink->waiting == sizeof sink->piece) spill(sink);
        sink->piece[sink->waiting++] = c;
    } else if (sink->len + 1 < sink->size) {
        sink->out[sink->len] = c;
    }
    sink->len++;
}

static void pad(struct sink *sink, char c, int count) {
    while (count-- > 0) emit(sink, c);
}

static int format(struct sink *sink, const char *f, va_list args) {
    for (; *f; f++) {
        if (*f != '%') {
            emit(sink, *f);
            continue;
        }
        int left = 0, zero = 0, plus = 0, space = 0, alternate = 0;
        for (;; f++) {
            if (f[1] == '-') left = 1;
            else if (f[1] == '0') zero = 1;
            else if (f[1] == '+') plus = 1;
            else if (f[1] == ' ') space = 1;
            else if (f[1] == '#') alternate = 1;
            else break;
        }
        f++;
        int width = 0, precision = -1;
        if (*f == '*') {
            width = va_arg(args, int);
            if (width < 0) left = 1, width = -width;
            f++;
        } else {
            while (*f >= '0' && *f <= '9') width = width * 10 + *f++ - '0';
        }
        if (*f == '.') {
            f++;
            precision = 0;
            if (*f == '*') {
                precision = va_arg(args, int);
                f++;
            } else {
                while (*f >= '0' && *f <= '9') precision = precision * 10 + *f++ - '0';
            }
        }
        int size = 0; /* 1 long, 2 long long and intmax, -1 short, -2 char, 3 size_t/ptrdiff, 4 long double */
        for (;; f++) {
            if (*f == 'l') size = size == 1 ? 2 : 1;
            else if (*f == 'h') size = size == -1 ? -2 : -1;
            else if (*f == 'z' || *f == 't') size = 3;
            else if (*f == 'j' || *f == 'q') size = 2;
            else if (*f == 'L') size = 4;
            else break;
        }
        char c = *f;
        if (!c) break;
        if (c == '%') {
            emit(sink, '%');
            continue;
        }
        if (c == 'c') {
            if (!left) pad(sink, ' ', width - 1);
            emit(sink, (char)va_arg(args, int));
            if (left) pad(sink, ' ', width - 1);
            continue;
        }
        if (c == 's') {
            const char *s = va_arg(args, const char *);
            if (!s) s = "(null)";
            int len = (int)strnlen(s, precision < 0 ? (size_t)-1 : (size_t)precision);
            if (!left) pad(sink, ' ', width - len);
            for (int i = 0; i < len; i++) emit(sink, s[i]);
            if (left) pad(sink, ' ', width - len);
            continue;
        }
        if (c == 'n') {
            *va_arg(args, int *) = (int)sink->len;
            continue;
        }
        if ((c | 32) == 'a' || ((c | 32) >= 'e' && (c | 32) <= 'g')) {
            double number = size == 4 ? (double)va_arg(args, long double) : va_arg(args, double);
            char text[FLOAT_TEXT];
            size_t zeros_at;
            int zeros, minus = __builtin_signbit(number) != 0;
            size_t len = __delta_float_text(text, minus ? -number : number, c, precision, alternate, &zeros_at, &zeros);
            int real = text[0] >= '0' && text[0] <= '9';
            /* The sign and 0x are before zeros that fill the width. */
            char prefix[4] = {0};
            if (minus || plus || space) prefix[0] = minus ? '-' : plus ? '+' : ' ';
            if ((c | 32) == 'a' && real) strcat(prefix, c == 'a' ? "0x" : "0X");
            int rest = width - (int)(strlen(prefix) + len) - zeros;
            if (!left && !(zero && real)) pad(sink, ' ', rest);
            for (const char *p = prefix; *p; p++) emit(sink, *p);
            if (!left && zero && real) pad(sink, '0', rest);
            for (size_t i = 0; i <= len; i++) {
                if (i == zeros_at) pad(sink, '0', zeros);
                if (i < len) emit(sink, text[i]);
            }
            if (left) pad(sink, ' ', rest);
            continue;
        }
        unsigned long long value;
        int negative = 0, base = 10, upper = 0;
        if (c == 'd' || c == 'i') {
            long long v = size == 2 ? va_arg(args, long long)
                        : size == 1 || size == 3 ? (long long)va_arg(args, long)
                        : va_arg(args, int);
            if (size == -1) v = (short)v;
            if (size == -2) v = (signed char)v;
            negative = v < 0;
            value = negative ? -(unsigned long long)v : (unsigned long long)v;
        } else if (c == 'u' || c == 'x' || c == 'X' || c == 'o' || c == 'p') {
            if (c == 'p') {
                value = (uintptr_t)va_arg(args, void *);
                alternate = 1;
            } else {
                value = size == 2 ? va_arg(args, unsigned long long)
                      : size == 1 || size == 3 ? (unsigned long long)va_arg(args, unsigned long)
                      : va_arg(args, unsigned int);
                if (size == -1) value = (unsigned short)value;
                if (size == -2) value = (unsigned char)value;
            }
            base = c == 'o' ? 8 : c == 'u' ? 10 : 16;
            upper = c == 'X';
        } else {
            /* Not known: shown as it is. */
            emit(sink, '%');
            emit(sink, c);
            continue;
        }
        char digits[24];
        int len = 0;
        do {
            int d = (int)(value % (unsigned)base);
            digits[len++] = (char)(d < 10 ? '0' + d : (upper ? 'A' : 'a') + d - 10);
            value /= (unsigned)base;
        } while (value);
        if (precision == 0 && len == 1 && digits[0] == '0') len = 0;
        int zeros = precision > len ? precision - len : 0;
        const char *prefix = negative ? "-" : plus ? "+" : space ? " " : "";
        if (alternate && base == 16) prefix = upper ? "0X" : "0x";
        if (alternate && base == 8 && zeros == 0) prefix = "0";
        int total = (int)strlen(prefix) + zeros + len;
        if (zero && !left && precision < 0) {
            zeros += width - total;
            total = width;
        }
        if (!left) pad(sink, ' ', width - total);
        for (const char *p = prefix; *p; p++) emit(sink, *p);
        pad(sink, '0', zeros);
        while (len) emit(sink, digits[--len]);
        if (left) pad(sink, ' ', width - total);
    }
    return (int)sink->len;
}

int vsnprintf(char *out, size_t size, const char *f, va_list args) {
    /* The piece stays as it is: this is called often. */
    struct sink sink;
    sink.out = out, sink.size = size, sink.len = 0, sink.file = NULL;
    int len = format(&sink, f, args);
    if (size) out[sink.len < size ? sink.len : size - 1] = 0;
    return len;
}

int vsprintf(char *out, const char *f, va_list args) { return vsnprintf(out, (size_t)-1, f, args); }

int vfprintf(FILE *file, const char *f, va_list args) {
    struct sink sink;
    sink.len = sink.waiting = 0, sink.file = file, sink.failed = 0;
    lock(file);
    int len = format(&sink, f, args);
    spill(&sink);
    unlock(file);
    return sink.failed ? -1 : len;
}

int vprintf(const char *f, va_list args) { return vfprintf(stdout, f, args); }

#define WITH_ARGS(call)            \
    va_list args;                  \
    va_start(args, f);             \
    int result = call;             \
    va_end(args);                  \
    return result

int printf(const char *f, ...) { WITH_ARGS(vfprintf(stdout, f, args)); }
int fprintf(FILE *file, const char *f, ...) { WITH_ARGS(vfprintf(file, f, args)); }
int sprintf(char *out, const char *f, ...) { WITH_ARGS(vsnprintf(out, (size_t)-1, f, args)); }
int snprintf(char *out, size_t size, const char *f, ...) { WITH_ARGS(vsnprintf(out, size, f, args)); }

FILE *fopen(const char *path, const char *mode) {
    int flags = O_RDONLY;
    if (mode[0] == 'w') flags = O_WRONLY | O_CREAT | O_TRUNC;
    if (mode[0] == 'a') flags = O_WRONLY | O_CREAT | O_APPEND;
    if (strchr(mode, '+')) flags = (flags & ~O_WRONLY) | O_RDWR;
    int fd = open(path, flags, 0666);
    if (fd < 0) return NULL;
    FILE *file = new_file(fd, NULL);
    if (!file) {
        close(fd);
        errno = ENOMEM;
    }
    return file;
}

FILE *open_memstream(char **out, size_t *len) {
    struct memory *memory = malloc(sizeof(struct memory));
    char *data = calloc(1, 128);
    FILE *file = memory && data ? new_file(-1, memory) : NULL;
    if (!file) {
        free(memory);
        free(data);
        errno = ENOMEM;
        return NULL;
    }
    *memory = (struct memory){out, len, data, 0, 128};
    show(memory);
    return file;
}

int fclose(FILE *file) {
    int result = 0;
    lock(file);
    if (file->memory) {
        /* The text now belongs to the program. */
        show(file->memory);
        free(file->memory);
    } else {
        result = flush(file);
        give_back(file);
        /* The error of the write is what the program wants to know. */
        int error = errno;
        if (close(file->fd)) result = EOF;
        else errno = error;
    }
    unlock(file);
    drop_file(file);
    return result;
}

/* Writes what waits, unless another thread keeps the file for too many rounds. */
static int flush_within(FILE *file, int rounds) {
    if (file->memory) show(file->memory);
    /* One that is read stays alone: a thread may wait for input there. */
    if (!file->writing || !lock_within(file, rounds)) return 0;
    int result = flush(file);
    unlock(file);
    return result;
}

static int flush_all(int rounds) {
    int result = 0;
    for (int i = 0; i < 3; i++) result |= flush_within(&files[i], rounds);
    lock(&list);
    for (FILE *file = opened; file; file = file->next) result |= flush_within(file, rounds);
    unlock(&list);
    return result;
}

int fflush(FILE *file) {
    int result = 0;
    if (!file) {
        result = flush_all(0);
    } else {
        lock(file);
        if (file->memory) show(file->memory);
        else if (file->writing) result = flush(file);
        else give_back(file);
        unlock(file);
    }
    __delta_flush_terminal();
    return result;
}

/* At exit, after the functions of atexit. */
void __delta_end_streams(void) {
    flush_all(100);
    /* Another program that has the same file goes on where this one has stopped reading. */
    for (int i = 0; i < 3; i++) give_back(&files[i]);
    for (FILE *file = opened; file; file = file->next)
        if (!file->memory) give_back(file);
}

/* Makes sure that there is something to read in the buffer. */
static int fill(FILE *file) {
    if (file->writing) {
        if (flush(file)) return 0;
        file->writing = 0;
        file->start = file->end = file->bytes ? UNGET : 0;
    }
    if (file->start < file->end) return 1;
    /* The end stays until clearerr, fseek or ungetc (C11): one Ctrl+D ends `od` and `cat`. */
    if (file->eof) return 0;
    prepare(file);
    /* A question is shown before the program waits for the answer. */
    if (stdout->writing && stdout->end && file != stdout && mode_of(stdout) == _IOLBF && lock_within(stdout, 100)) {
        flush(stdout);
        unlock(stdout);
    }
    ssize_t got = read(file->fd, file->bytes + UNGET, file->mode == _IONBF ? 1 : file->size);
    file->start = file->end = UNGET;
    if (got > 0) {
        file->end += (size_t)got;
        return 1;
    }
    if (got < 0) file->error = 1;
    else file->eof = 1;
    return 0;
}

int fgetc(FILE *file) {
    lock(file);
    int c = fill(file) ? file->bytes[file->start++] : EOF;
    unlock(file);
    return c;
}

int getc(FILE *file) { return fgetc(file); }
int getchar(void) { return fgetc(stdin); }

int ungetc(int c, FILE *file) {
    if (c == EOF) return EOF;
    lock(file);
    if (file->writing && !flush(file)) {
        file->writing = 0;
        file->start = file->end = file->bytes ? UNGET : 0;
    }
    prepare(file);
    if (file->writing || file->start == 0) {
        c = EOF;
    } else {
        file->bytes[--file->start] = (unsigned char)c;
        file->eof = 0;
        c = (unsigned char)c;
    }
    unlock(file);
    return c;
}

/* Copies what can be read now, at most `most` bytes and only up to the first `delimiter`, if that is
 * not EOF. Returns 0 at the end. */
static size_t take(FILE *file, char *out, size_t most, int delimiter) {
    if (!fill(file)) return 0;
    const unsigned char *from = file->bytes + file->start;
    size_t len = file->end - file->start;
    if (len > most) len = most;
    const unsigned char *found = delimiter == EOF ? NULL : memchr(from, delimiter, len);
    if (found) len = (size_t)(found - from) + 1;
    memcpy(out, from, len);
    file->start += len;
    return len;
}

char *fgets(char *out, int size, FILE *file) {
    size_t len = 0;
    if (size < 1) return NULL;
    lock(file);
    while (len + 1 < (size_t)size) {
        size_t more = take(file, out + len, (size_t)size - 1 - len, '\n');
        len += more;
        if (!more || out[len - 1] == '\n') break;
    }
    unlock(file);
    if (len == 0) return NULL;
    out[len] = 0;
    return out;
}

int fputc(int c, FILE *file) {
    unsigned char byte = (unsigned char)c;
    size_t taken = 1;
    lock(file);
    /* The short way, for programs that write each letter alone. */
    if (file->writing && file->end && file->end < file->size && file->now == _IOFBF) file->bytes[file->end++] = byte;
    else taken = put(file, &byte, 1);
    unlock(file);
    return taken ? byte : EOF;
}

int putc(int c, FILE *file) { return fputc(c, file); }
int putchar(int c) { return fputc(c, stdout); }

int fputs(const char *s, FILE *file) {
    size_t len = strlen(s);
    lock(file);
    size_t taken = put(file, s, len);
    unlock(file);
    return taken == len ? 0 : EOF;
}

int puts(const char *s) {
    lock(stdout);
    int result = fputs(s, stdout) == EOF || putchar('\n') == EOF ? EOF : 0;
    unlock(stdout);
    return result;
}

size_t fread(void *out, size_t size, size_t count, FILE *file) {
    if (!size || !count) return 0;
    char *p = out;
    size_t total = size * count, done = 0;
    lock(file);
    while (done < total) {
        size_t rest = total - done;
        /* Much is read straight to where it belongs. */
        if (!file->memory && !file->writing && !file->eof && file->start == file->end && rest >= SIZE) {
            ssize_t got = read(file->fd, p + done, rest);
            if (got <= 0) {
                if (got == 0) file->eof = 1;
                else file->error = 1;
                break;
            }
            done += (size_t)got;
            continue;
        }
        size_t more = take(file, p + done, rest, EOF);
        if (!more) break;
        done += more;
    }
    unlock(file);
    return done / size;
}

size_t fwrite(const void *data, size_t size, size_t count, FILE *file) {
    if (!size || !count) return 0;
    lock(file);
    size_t taken = put(file, data, size * count);
    unlock(file);
    return taken / size;
}

int fseeko(FILE *file, off_t offset, int whence) {
    int result = -1;
    lock(file);
    if (!flush(file)) {
        /* The program does not know what was read ahead. */
        if (whence == SEEK_CUR && !file->writing) offset -= (off_t)(file->end - file->start);
        if (lseek(file->fd, offset, whence) >= 0) {
            file->writing = 0;
            file->start = file->end = file->bytes ? UNGET : 0;
            file->eof = 0;
            result = 0;
        }
    }
    unlock(file);
    return result;
}

off_t ftello(FILE *file) {
    off_t place = -1;
    lock(file);
    if (!flush(file)) {
        place = lseek(file->fd, 0, SEEK_CUR);
        if (place >= 0 && !file->writing) place -= (off_t)(file->end - file->start);
    }
    unlock(file);
    return place;
}

int fseek(FILE *file, long offset, int whence) { return fseeko(file, offset, whence); }
long ftell(FILE *file) { return (long)ftello(file); }
void rewind(FILE *file) { fseek(file, 0, SEEK_SET); file->error = 0; }
int feof(FILE *file) { return file->eof; }
int ferror(FILE *file) { return file->error; }
int fileno(FILE *file) { return file->fd; }
int remove(const char *path) { return unlink(path); }

void perror(const char *what) {
    const char *text = strerror(errno);
    if (what && *what) fprintf(stderr, "%s: %s\n", what, text);
    else fprintf(stderr, "%s\n", text);
}

void clearerr(FILE *file) {
    file->error = 0;
    file->eof = 0;
}

FILE *fdopen(int fd, const char *mode) {
    (void)mode;
    if (fd < 0) {
        errno = EBADF;
        return NULL;
    }
    return new_file(fd, NULL);
}

FILE *freopen(const char *path, const char *mode, FILE *file) {
    FILE *other = fopen(path, mode);
    if (!other) return NULL;
    lock(file);
    flush(file);
    give_back(file);
    int moved = dup2(other->fd, file->fd);
    file->writing = 0;
    file->start = file->end = file->bytes ? UNGET : 0;
    clearerr(file);
    unlock(file);
    /* A file that was closed gets the same number again. */
    if (other->fd == file->fd) drop_file(other);
    else fclose(other);
    return moved < 0 ? NULL : file;
}

ssize_t getdelim(char **line, size_t *size, int delimiter, FILE *file) {
    size_t length = 0;
    if (!*line || *size == 0) {
        *size = 128;
        *line = malloc(*size);
        if (!*line) return -1;
    }
    delimiter = (unsigned char)delimiter;
    lock(file);
    for (;;) {
        if (length + 2 > *size) {
            char *more = realloc(*line, *size * 2);
            if (!more) {
                unlock(file);
                return -1;
            }
            *line = more;
            *size *= 2;
        }
        size_t more = take(file, *line + length, *size - 1 - length, delimiter);
        length += more;
        if (!more || (unsigned char)(*line)[length - 1] == delimiter) break;
    }
    unlock(file);
    (*line)[length] = 0;
    return length ? (ssize_t)length : -1;
}

ssize_t getline(char **line, size_t *size, FILE *file) { return getdelim(line, size, '\n', file); }

/* The buffer of the program is not used: this library has its own. */
int setvbuf(FILE *file, char *buffer, int mode, size_t size) {
    (void)buffer;
    (void)size;
    if (mode != _IOFBF && mode != _IOLBF && mode != _IONBF) {
        errno = EINVAL;
        return -1;
    }
    lock(file);
    flush(file);
    file->mode = mode;
    unlock(file);
    return 0;
}

void setbuf(FILE *file, char *buffer) { setvbuf(file, buffer, buffer ? _IOFBF : _IONBF, BUFSIZ); }
void setlinebuf(FILE *file) { setvbuf(file, NULL, _IOLBF, 0); }
