/* Users (libdelta-posix). Every program is root with uid 0; accounts that are
 * logged in have numbers too, which are the owners of programs in /proc. */
#ifndef _PWD_H
#define _PWD_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
struct passwd {
    char *pw_name;
    char *pw_passwd;
    uid_t pw_uid;
    gid_t pw_gid;
    char *pw_gecos;
    char *pw_dir;
    char *pw_shell;
};
struct passwd *getpwnam(const char *name);
struct passwd *getpwuid(uid_t uid);
int getpwnam_r(const char *name, struct passwd *out, char *buffer, size_t size, struct passwd **result);
int getpwuid_r(uid_t uid, struct passwd *out, char *buffer, size_t size, struct passwd **result);
void setpwent(void);
void endpwent(void);
struct passwd *getpwent(void);
#ifdef __cplusplus
}
#endif
#endif
