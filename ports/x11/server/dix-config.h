/* The options of Xwayland that its Meson build would write, for Hollow Star OS: software rendering,
 * sockets of AF_UNIX only, no shared memory of System V, no GLX. */
#ifndef _DIX_CONFIG_H_
#define _DIX_CONFIG_H_ 1
#define _GNU_SOURCE 1
#define MONOTONIC_CLOCK 1
#define X_BYTE_ORDER X_LITTLE_ENDIAN
#if __SIZEOF_LONG__ == 8
#define _XSERVER64 1
#endif
#define SERVER_MISC_CONFIG_PATH "/system/share/X11"
#define PROJECTROOT "/system"
#define SYSCONFDIR "/system/etc"
#define COMPILEDDEFAULTFONTPATH "/system/share/fonts/X11/misc,built-ins"

#define HAVE_DLFCN_H 1
#define HAVE_FNMATCH_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRING_H 1
#define HAVE_STRINGS_H 1
#define HAVE_SYS_UTSNAME_H 1
#define HAVE_SYS_SYSMACROS_H 1
#define HAVE_GETRANDOM 1
#define HAVE_CBRT 1
#define HAVE_EPOLL_CREATE1 1
#define HAVE_GETUID 1
#define HAVE_GETEUID 1
#define HAVE_GETADDRINFO 1
#define HAVE_INET_NTOP 1
/* Programs never have more rights than who starts them. */
#define HAVE_ISSETUGID 1
#define issetugid() 0
#define HAVE_LIBXCVT 1
#define HAVE_MEMFD_CREATE 1
#define HAVE_MMAP 1
#define HAVE_POLL 1
#define HAVE_SETEUID 1
#define HAVE_SETITIMER 1
#define HAVE_SHA1_IN_LIBC 1
#define HAVE_SIGACTION 1
#define HAVE_SIGPROCMASK 1
#define HAVE_SOCKLEN_T 1
#define HAVE_STRCASECMP 1
#define HAVE_STRCASESTR 1
#define HAVE_STRLCAT 1
#define HAVE_STRLCPY 1
#define HAVE_STRNCASECMP 1
#define HAVE_STRNDUP 1
#define HAVE_STRUCT_SOCKADDR_STORAGE 1
#define HAVE_VASPRINTF 1
#define HAVE_VSNPRINTF 1
#define _XTYPEDEF_POINTER 1
#define _XITYPEDEF_POINTER 1

#define LISTEN_TCP 0
#define LISTEN_UNIX 1
#define LISTEN_LOCAL 1
#define XTRANS_SEND_FDS 1
#define UNIXCONN 1

#define COMPOSITE 1
#define DAMAGE 1
#define DBE 1
#define DPMSExtension 1
#define PANORAMIX 1
#define PRESENT 1
#define RANDR 1
#define RES 1
#define RENDER 1
#define SCREENSAVER 1
#define SHAPE 1
#define XACE 1
#define XCMISC 1
#define XF86VIDMODE 1
#define XFIXES 1
#define XINERAMA 1
#define XINPUT 1
#define XRECORD 1
#define XSYNC 1
#define XTEST 1
#define X_REGISTRY_RESOURCE 1

#define XVENDORNAME "Hollow Star OS"
#define XVENDORNAMESHORT "X.Org"
#define __VENDORDWEBSUPPORT__ "https://www.x.org"
#define BUILDERADDR "https://github.com/natamodrz/hollow-star-os"
#define BUILDERSTRING ""
#define XKB_DFLT_RULES "evdev"
#define __XSERVERNAME__ "Xorg"
#endif
