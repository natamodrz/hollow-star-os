/* Groups (libdelta-posix). There is one group, root, with gid 0. */
#ifndef _GRP_H
#define _GRP_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
struct group {
    char *gr_name;
    char *gr_passwd;
    gid_t gr_gid;
    char **gr_mem;
};
struct group *getgrnam(const char *name);
struct group *getgrgid(gid_t gid);
void setgrent(void);
void endgrent(void);
struct group *getgrent(void);
int getgroups(int size, gid_t list[]);
int setgroups(size_t size, const gid_t *list);
int getgrouplist(const char *user, gid_t group, gid_t *list, int *count);
int initgroups(const char *user, gid_t group);
#ifdef __cplusplus
}
#endif
#endif
