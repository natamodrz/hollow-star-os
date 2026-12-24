/* Local sockets (libdelta-posix, src/local.rs). A path that starts with 0 has no file. */
#ifndef _SYS_UN_H
#define _SYS_UN_H
#include <string.h>
#include <sys/socket.h>
#ifdef __cplusplus
extern "C" {
#endif
struct sockaddr_un {
    sa_family_t sun_family;
    char sun_path[108];
};
#define SUN_LEN(un) (sizeof(sa_family_t) + strlen((un)->sun_path))
#ifdef __cplusplus
}
#endif
#endif
