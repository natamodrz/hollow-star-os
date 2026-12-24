#ifndef _TIME_H
#define _TIME_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
struct timespec {
    time_t tv_sec;
    long tv_nsec;
};
struct tm {
    int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst;
};
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1
#define CLOCKS_PER_SEC 1000000L
typedef int clockid_t;
/* Seconds since 1970, from the clock of the PC (local time). */
time_t time(time_t *out);
int clock_gettime(clockid_t clock, struct timespec *out);
/* Always fails: only the settings set the clock. */
int clock_settime(clockid_t clock, const struct timespec *now);
struct itimerspec {
    struct timespec it_interval, it_value;
};
int nanosleep(const struct timespec *wanted, struct timespec *left);
clock_t clock(void);
struct tm *gmtime(const time_t *when);
struct tm *gmtime_r(const time_t *when, struct tm *out);
struct tm *localtime(const time_t *when);
struct tm *localtime_r(const time_t *when, struct tm *out);
time_t mktime(struct tm *tm);
size_t strftime(char *out, size_t size, const char *format, const struct tm *tm);
char *strptime(const char *text, const char *format, struct tm *tm);
/* The clock has local time, and there are no time zones. */
void tzset(void);
char *asctime(const struct tm *time);
char *asctime_r(const struct tm *time, char *out);
char *ctime(const time_t *when);
char *ctime_r(const time_t *when, char *out);
#ifdef __cplusplus
}
#endif
#endif
