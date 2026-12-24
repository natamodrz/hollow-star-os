/* printf and FILE, for C programs (libdelta-posix). The bytes go through read and write, so the
 * Rust part decides where they end up. */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "float-text.h"

struct FILE {
    int fd;
    int error;
    int eof;
    int unget;
    /* Of open_memstream, or null. */
    struct memory *memory;
};

/* Text that grows in memory, and where the program wants to find it. */
struct memory {
    char **out;
    size_t *len;
    char *data;
    size_t used, room;
};

static FILE files[3] = {{0, 0, 0, EOF, NULL}, {1, 0, 0, EOF, NULL}, {2, 0, 0, EOF, NULL}};
FILE *stdin = &files[0], *stdout = &files[1], *stderr = &files[2];

static ssize_t put(FILE *file, const void *data, size_t len) {
    struct memory *memory = file->memory;
    if (!memory) return write(file->fd, data, len);
    if (len >= memory->room - memory->used) {
        size_t room = memory->room;
        while (room - memory->used <= len) {
            if (room > (size_t)-1 / 2) return errno = ENOMEM, -1;
            room *= 2;
        }
        char *more = realloc(memory->data, room);
        if (!more) return errno = ENOMEM, -1;
        memory->data = more;
        memory->room = room;
    }
    memcpy(memory->data + memory->used, data, len);
    memory->used += len;
    memory->data[memory->used] = 0;
    return (ssize_t)len;
}

static void show(struct memory *memory) {
    *memory->out = memory->data;
    *memory->len = memory->used;
}

/* Where formatted text goes: into memory, or into a file. */
struct sink {
    char *out;
    size_t size;
    size_t len;
    FILE *file;
};

static void emit(struct sink *sink, char c) {
    if (sink->file) {
        fputc(c, sink->file);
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
    struct sink sink = {out, size, 0, NULL};
    int len = format(&sink, f, args);
    if (size) out[sink.len < size ? sink.len : size - 1] = 0;
    return len;
}

int vsprintf(char *out, const char *f, va_list args) { return vsnprintf(out, (size_t)-1, f, args); }

int vfprintf(FILE *file, const char *f, va_list args) {
    struct sink sink = {NULL, 0, 0, file};
    return format(&sink, f, args);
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
    FILE *file = malloc(sizeof(FILE));
    if (!file) {
        close(fd);
        errno = ENOMEM;
        return NULL;
    }
    *file = (FILE){fd, 0, 0, EOF, NULL};
    return file;
}

FILE *open_memstream(char **out, size_t *len) {
    FILE *file = malloc(sizeof(FILE));
    struct memory *memory = malloc(sizeof(struct memory));
    char *data = calloc(1, 128);
    if (!file || !memory || !data) {
        free(file);
        free(memory);
        free(data);
        errno = ENOMEM;
        return NULL;
    }
    *memory = (struct memory){out, len, data, 0, 128};
    *file = (FILE){-1, 0, 0, EOF, memory};
    show(memory);
    return file;
}

int fclose(FILE *file) {
    if (file->memory) {
        /* The text now belongs to the program. */
        show(file->memory);
        free(file->memory);
        free(file);
        return 0;
    }
    int result = close(file->fd);
    if (file < files || file >= files + 3) free(file);
    return result ? EOF : 0;
}

void __delta_flush_terminal(void);

int fflush(FILE *file) {
    // Files are written at once; only the terminal keeps a short buffer.
    if (file && file->memory) {
        show(file->memory);
        return 0;
    }
    __delta_flush_terminal();
    return 0;
}

int fgetc(FILE *file) {
    if (file->unget != EOF) {
        int c = file->unget;
        file->unget = EOF;
        return c;
    }
    /* The end stays until clearerr, fseek or ungetc (C11): one Ctrl+D ends `od` and `cat`. */
    if (file->eof) return EOF;
    unsigned char c;
    ssize_t got = read(file->fd, &c, 1);
    if (got == 1) return c;
    if (got < 0) file->error = 1;
    else file->eof = 1;
    return EOF;
}

int getc(FILE *file) { return fgetc(file); }

/* The terminal gives whole lines, so stdin keeps the rest of one. */
int getchar(void) {
    static char line[256];
    static int len, next;
    if (stdin->unget != EOF) return fgetc(stdin);
    if (next >= len) {
        if (stdin->eof) return EOF;
        ssize_t got = read(0, line, sizeof line);
        if (got <= 0) {
            stdin->eof = 1;
            return EOF;
        }
        len = (int)got;
        next = 0;
    }
    return (unsigned char)line[next++];
}

int ungetc(int c, FILE *file) {
    if (c == EOF) return EOF;
    file->unget = c;
    file->eof = 0;
    return c;
}

char *fgets(char *out, int size, FILE *file) {
    int i = 0;
    while (i + 1 < size) {
        int c = file == stdin ? getchar() : fgetc(file);
        if (c == EOF) break;
        out[i++] = (char)c;
        if (c == '\n') break;
    }
    if (i == 0) return NULL;
    out[i] = 0;
    return out;
}

int fputc(int c, FILE *file) {
    unsigned char byte = (unsigned char)c;
    if (put(file, &byte, 1) != 1) {
        file->error = 1;
        return EOF;
    }
    return byte;
}

int putc(int c, FILE *file) { return fputc(c, file); }
int putchar(int c) { return fputc(c, stdout); }

int fputs(const char *s, FILE *file) {
    size_t len = strlen(s);
    return put(file, s, len) == (ssize_t)len ? 0 : EOF;
}

int puts(const char *s) {
    if (fputs(s, stdout) == EOF) return EOF;
    return putchar('\n') == EOF ? EOF : 0;
}

size_t fread(void *out, size_t size, size_t count, FILE *file) {
    if (!size || !count) return 0;
    char *p = out;
    size_t total = size * count, done = 0;
    while (done < total) {
        /* A byte from ungetc comes first, and the terminal gives single bytes. */
        if (file->fd == 0 || file->unget != EOF || file->eof) {
            int c = fgetc(file);
            if (c == EOF) break;
            p[done++] = (char)c;
            continue;
        }
        ssize_t got = read(file->fd, p + done, total - done);
        if (got <= 0) {
            if (got == 0) file->eof = 1;
            else file->error = 1;
            break;
        }
        done += (size_t)got;
    }
    return done / size;
}

size_t fwrite(const void *data, size_t size, size_t count, FILE *file) {
    if (!size || !count) return 0;
    ssize_t written = put(file, data, size * count);
    if (written < 0) {
        file->error = 1;
        return 0;
    }
    return (size_t)written / size;
}

int fseek(FILE *file, long offset, int whence) {
    file->unget = EOF;
    file->eof = 0;
    return lseek(file->fd, offset, whence) < 0 ? -1 : 0;
}

long ftell(FILE *file) { return (long)lseek(file->fd, 0, SEEK_CUR) - (file->unget != EOF); }
void rewind(FILE *file) { fseek(file, 0, SEEK_SET); file->error = 0; }
int feof(FILE *file) { return file->eof; }
int ferror(FILE *file) { return file->error; }
int fileno(FILE *file) { return file->fd; }
int remove(const char *path) { return unlink(path); }

void perror(const char *what) {
    if (what && *what) fprintf(stderr, "%s: ", what);
    fprintf(stderr, "%s\n", strerror(errno));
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
    FILE *file = malloc(sizeof(FILE));
    if (!file) {
        errno = ENOMEM;
        return NULL;
    }
    *file = (FILE){fd, 0, 0, EOF, NULL};
    return file;
}

FILE *freopen(const char *path, const char *mode, FILE *file) {
    FILE *opened = fopen(path, mode);
    if (!opened) return NULL;
    int fd = opened->fd;
    free(opened);
    if (dup2(fd, file->fd) < 0) {
        close(fd);
        return NULL;
    }
    close(fd);
    clearerr(file);
    file->unget = EOF;
    return file;
}

int fseeko(FILE *file, off_t offset, int whence) {
    if (lseek(file->fd, offset, whence) < 0) return -1;
    file->eof = 0;
    file->unget = EOF;
    return 0;
}

off_t ftello(FILE *file) { return lseek(file->fd, 0, SEEK_CUR); }

ssize_t getdelim(char **line, size_t *size, int delimiter, FILE *file) {
    size_t length = 0;
    int c;
    if (!*line || *size == 0) {
        *size = 128;
        *line = malloc(*size);
        if (!*line) return -1;
    }
    while ((c = fgetc(file)) != EOF) {
        if (length + 2 > *size) {
            char *more = realloc(*line, *size * 2);
            if (!more) return -1;
            *line = more;
            *size *= 2;
        }
        (*line)[length++] = (char)c;
        if (c == delimiter) break;
    }
    (*line)[length] = 0;
    return length ? (ssize_t)length : -1;
}

ssize_t getline(char **line, size_t *size, FILE *file) { return getdelim(line, size, '\n', file); }

int setvbuf(FILE *file, char *buffer, int mode, size_t size) {
    (void)file;
    (void)buffer;
    (void)mode;
    (void)size;
    return 0;
}

void setbuf(FILE *file, char *buffer) { (void)file; (void)buffer; }
void setlinebuf(FILE *file) { (void)file; }
