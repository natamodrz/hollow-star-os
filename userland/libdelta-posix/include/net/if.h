/* Network interfaces (libdelta-posix). */
#ifndef _NET_IF_H
#define _NET_IF_H
#include <sys/socket.h>
#define IF_NAMESIZE 16
#define IFNAMSIZ IF_NAMESIZE
unsigned int if_nametoindex(const char *name);
char *if_indextoname(unsigned int index, char *name);
#endif
