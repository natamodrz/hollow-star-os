/* Semaphores of System V (libdelta-posix, src/semaphores.rs). */
#ifndef _SYS_SEM_H
#define _SYS_SEM_H
#include <stddef.h>
#include <sys/ipc.h>
#include <sys/types.h>
#include <time.h>
#ifdef __cplusplus
extern "C" {
#endif
#define SEM_UNDO 010000
#define GETPID 11
#define GETVAL 12
#define GETALL 13
#define GETNCNT 14
#define GETZCNT 15
#define SETVAL 16
#define SETALL 17
struct sembuf {
    unsigned short sem_num;
    short sem_op, sem_flg;
};
struct semid_ds {
    struct ipc_perm sem_perm;
    time_t sem_otime;
    unsigned long __unused1;
    time_t sem_ctime;
    unsigned long __unused2;
    unsigned long sem_nsems;
    unsigned long __unused3[2];
};
struct seminfo {
    int semmap, semmni, semmns, semmnu, semmsl, semopm, semume, semusz, semvmx, semaem;
};
/* Programs declare `union semun` themselves, as on Linux. */
#define _SEM_SEMUN_UNDEFINED 1
int semget(key_t key, int count, int flags);
int semop(int id, struct sembuf *steps, size_t count);
int semtimedop(int id, struct sembuf *steps, size_t count, const struct timespec *limit);
int semctl(int id, int semaphore, int command, ...);
/* For lin-compat: negative errors instead of `errno`, for several threads at once. `ms` < 0: no limit. */
long delta_semop(int id, const struct sembuf *steps, size_t count, long long ms);
long delta_semctl(int id, int semaphore, int command, void *argument);
#ifdef __cplusplus
}
#endif
#endif
