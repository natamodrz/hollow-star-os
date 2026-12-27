/* What shared memory, semaphores and message queues of System V have in common. */
#ifndef _SYS_IPC_H
#define _SYS_IPC_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef int key_t;
#define IPC_PRIVATE ((key_t)0)
#define IPC_CREAT 01000
#define IPC_EXCL 02000
#define IPC_NOWAIT 04000
#define IPC_RMID 0
#define IPC_SET 1
#define IPC_STAT 2
#define IPC_INFO 3
struct ipc_perm {
    key_t __key;
    uint32_t uid, gid, cuid, cgid, mode;
    unsigned short __seq, __pad;
    unsigned long __unused[2];
};
key_t ftok(const char *path, int project);
#ifdef __cplusplus
}
#endif
#endif
