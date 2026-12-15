/* Scheduling (libdelta-posix). */
#ifndef _SCHED_H
#define _SCHED_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
struct sched_param {
    int sched_priority;
};
#define SCHED_OTHER 0
#define SCHED_FIFO 1
#define SCHED_RR 2
int sched_yield(void);
int sched_get_priority_max(int policy);
int sched_get_priority_min(int policy);
typedef struct {
    unsigned long bits[16];
} cpu_set_t;
#define CPU_SETSIZE 1024
#define CPU_ZERO(set) __builtin_memset((set), 0, sizeof(cpu_set_t))
#define CPU_SET(cpu, set) ((set)->bits[(cpu) / (8 * sizeof(long))] |= 1UL << ((cpu) % (8 * sizeof(long))))
#define CPU_ISSET(cpu, set) (((set)->bits[(cpu) / (8 * sizeof(long))] >> ((cpu) % (8 * sizeof(long)))) & 1)
#define CPU_COUNT(set) __hollow_cpu_count(set)
int __hollow_cpu_count(const cpu_set_t *set);
int sched_getaffinity(pid_t pid, size_t size, cpu_set_t *set);
int sched_setaffinity(pid_t pid, size_t size, const cpu_set_t *set);
#ifdef __cplusplus
}
#endif
#endif
