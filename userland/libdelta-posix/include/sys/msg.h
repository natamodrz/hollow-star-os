/* Message queues of System V (libdelta-posix, src/semaphores.rs). */
#ifndef _SYS_MSG_H
#define _SYS_MSG_H
#include <stddef.h>
#include <sys/ipc.h>
#include <sys/types.h>
#include <time.h>
#ifdef __cplusplus
extern "C" {
#endif
#define MSG_NOERROR 010000
#define MSG_EXCEPT 020000
typedef unsigned long msgqnum_t, msglen_t;
struct msqid_ds {
    struct ipc_perm msg_perm;
    time_t msg_stime, msg_rtime, msg_ctime;
    unsigned long __msg_cbytes;
    msgqnum_t msg_qnum;
    msglen_t msg_qbytes;
    pid_t msg_lspid, msg_lrpid;
    unsigned long __unused[2];
};
struct msginfo {
    int msgpool, msgmap, msgmax, msgmnb, msgmni, msgssz, msgtql;
    unsigned short msgseg;
};
struct msgbuf {
    long mtype;
    char mtext[1];
};
int msgget(key_t key, int flags);
int msgctl(int id, int command, struct msqid_ds *about);
int msgsnd(int id, const void *message, size_t size, int flags);
ssize_t msgrcv(int id, void *message, size_t most, long type, int flags);
/* As in `sys/sem.h`. */
long delta_msgsnd(int id, const void *message, size_t size, int flags);
long delta_msgrcv(int id, void *message, size_t most, long type, int flags);
#ifdef __cplusplus
}
#endif
#endif
