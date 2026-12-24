/* For htop: only what it needs to ask, see syscall.h. */
#ifndef HTOP_LINUX_CAPABILITY_H
#define HTOP_LINUX_CAPABILITY_H
#define _LINUX_CAPABILITY_VERSION_3 0x20080522
struct __user_cap_header_struct { unsigned version; int pid; };
struct __user_cap_data_struct { unsigned effective, permitted, inheritable; };
#endif
