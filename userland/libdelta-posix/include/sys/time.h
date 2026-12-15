#ifndef _SYS_TIME_H
#define _SYS_TIME_H
#include <time.h>
#ifdef __cplusplus
extern "C" {
#endif
struct timeval {
    time_t tv_sec;
    long tv_usec;
};
struct itimerval {
    struct timeval it_interval;
    struct timeval it_value;
};
#define ITIMER_REAL 0
#define ITIMER_VIRTUAL 1
#define ITIMER_PROF 2
int getitimer(int which, struct itimerval *old);
int setitimer(int which, const struct itimerval *new_value, struct itimerval *old);
int gettimeofday(struct timeval *out, void *zone);
int settimeofday(const struct timeval *time, const void *zone);
int utimes(const char *path, const struct timeval times[2]);
#ifdef __cplusplus
}
#endif
#endif
