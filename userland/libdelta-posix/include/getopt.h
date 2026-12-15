/* Long options (libdelta-posix). */
#ifndef _GETOPT_H
#define _GETOPT_H
#include <unistd.h>
#ifdef __cplusplus
extern "C" {
#endif
#define no_argument 0
#define required_argument 1
#define optional_argument 2
struct option {
    const char *name;
    int has_arg;
    int *flag;
    int val;
};
int getopt_long(int argc, char *const argv[], const char *options, const struct option *longs, int *index);
int getopt_long_only(int argc, char *const argv[], const char *options, const struct option *longs, int *index);
#ifdef __cplusplus
}
#endif
#endif
