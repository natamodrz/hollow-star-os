#ifndef _STDIO_H
#define _STDIO_H
#include <stdarg.h>
#include <stddef.h>
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
#define EOF (-1)
#define BUFSIZ 1024
#define P_tmpdir "/tmp"
#define _IOFBF 0
#define _IOLBF 1
#define _IONBF 2
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
typedef struct FILE FILE;
extern FILE *stdin, *stdout, *stderr;
int printf(const char *format, ...);
int fprintf(FILE *file, const char *format, ...);
int sprintf(char *out, const char *format, ...);
int snprintf(char *out, size_t size, const char *format, ...);
int vprintf(const char *format, va_list args);
int vfprintf(FILE *file, const char *format, va_list args);
int vsprintf(char *out, const char *format, va_list args);
int vsnprintf(char *out, size_t size, const char *format, va_list args);
FILE *fopen(const char *path, const char *mode);
int fclose(FILE *file);
int fflush(FILE *file);
int fgetc(FILE *file);
int getc(FILE *file);
int getchar(void);
int ungetc(int c, FILE *file);
char *fgets(char *out, int size, FILE *file);
int fputc(int c, FILE *file);
int putc(int c, FILE *file);
int putchar(int c);
int fputs(const char *s, FILE *file);
int puts(const char *s);
size_t fread(void *out, size_t size, size_t count, FILE *file);
size_t fwrite(const void *data, size_t size, size_t count, FILE *file);
int fseek(FILE *file, long offset, int whence);
long ftell(FILE *file);
void rewind(FILE *file);
int feof(FILE *file);
int ferror(FILE *file);
int fileno(FILE *file);
void perror(const char *what);
int remove(const char *path);
int rename(const char *from, const char *to);
#define getc_unlocked getc
#define getchar_unlocked getchar
#define putc_unlocked putc
#define putchar_unlocked putchar
#define fgets_unlocked fgets
#define fputs_unlocked fputs
#define fileno_unlocked fileno
#define ferror_unlocked ferror
#define feof_unlocked feof
#define fflush_unlocked fflush
#define fwrite_unlocked fwrite
#define fread_unlocked fread
#define clearerr_unlocked clearerr
int sscanf(const char *text, const char *format, ...);
int vsscanf(const char *text, const char *format, va_list args);
int scanf(const char *format, ...);
int vscanf(const char *format, va_list args);
int fscanf(FILE *file, const char *format, ...);
int vfscanf(FILE *file, const char *format, va_list args);
int dprintf(int fd, const char *format, ...);
int vdprintf(int fd, const char *format, va_list args);
int asprintf(char **out, const char *format, ...);
int vasprintf(char **out, const char *format, va_list args);
FILE *fdopen(int fd, const char *mode);
/* Bash runs the command. */
FILE *popen(const char *command, const char *mode);
int pclose(FILE *file);
FILE *freopen(const char *path, const char *mode, FILE *file);
int fseeko(FILE *file, off_t offset, int whence);
off_t ftello(FILE *file);
ssize_t getline(char **line, size_t *size, FILE *file);
ssize_t getdelim(char **line, size_t *size, int delimiter, FILE *file);
void clearerr(FILE *file);
int setvbuf(FILE *file, char *buffer, int mode, size_t size);
void setbuf(FILE *file, char *buffer);
void setlinebuf(FILE *file);
FILE *tmpfile(void);
/* A file for writing in memory. `*out` is valid after fflush or fclose and belongs to the caller. */
FILE *open_memstream(char **out, size_t *len);
#ifdef __cplusplus
}
#endif
#endif
