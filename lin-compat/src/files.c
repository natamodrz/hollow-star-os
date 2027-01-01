/* Open files, folders and terminals. */
#include "linux.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <termios.h>
#include <unistd.h>

#define FOLDERS 512

/* Our C library has no descriptors for folders. */
static struct folder {
    int used, fd;
    DIR *list;
    /* An entry that did not fit into the last answer. */
    struct dirent *waiting;
    long number;
    char path[PATH_LENGTH];
} folders[FOLDERS];

static struct folder *folder_of(int fd) {
    for (int i = 0; i < FOLDERS; i++)
        if (folders[i].used && folders[i].fd == fd) return &folders[i];
    return 0;
}

static struct folder *new_folder(int fd, const char *path) {
    for (int i = 0; i < FOLDERS; i++)
        if (!folders[i].used) {
            memset(&folders[i], 0, sizeof folders[i]);
            folders[i].used = 1;
            folders[i].fd = fd;
            snprintf(folders[i].path, PATH_LENGTH, "%s", path);
            return &folders[i];
        }
    return 0;
}

void folder_copied(int fd, int copy) {
    struct folder *old = folder_of(copy);
    if (old && fd != copy) {
        if (old->list) closedir(old->list);
        old->used = 0;
    }
    struct folder *from = folder_of(fd);
    if (from && fd != copy) new_folder(copy, from->path);
}

/* Our C library has /tmp in another place, which it also tells. */
static void show_tmp(char path[PATH_LENGTH]) {
    static const char place[] = "/user/.tmp";
    size_t length = sizeof place - 1;
    if (!strncmp(path, place, length) && (!path[length] || path[length] == '/')) {
        memmove(path + 4, path + length, strlen(path + length) + 1);
        memcpy(path, "/tmp", 4);
    }
}

/* The folder of the program. */
static long current_folder(char out[PATH_LENGTH]) {
    if (!getcwd(out, PATH_LENGTH)) return result(-1);
    show_tmp(out);
    return 0;
}

long folder_path(int fd, char out[PATH_LENGTH]) {
    if (fd == AT_FDCWD) return current_folder(out);
    struct folder *folder = folder_of(fd);
    if (!folder) return -ENOTDIR;
    strcpy(out, folder->path);
    return 0;
}

/* Files that programs expect in every Linux system and that differ here from computer to computer:
 * a copy for this program with a line more. */
static struct filled {
    int fd, process;
    char name[64], seen[24];
} filled[8];

/* The copy goes with the last descriptor that this program has for it. */
static void close_filled(int fd) {
    for (struct filled *f = filled; f < filled + 8; f++) {
        if (!f->process || f->fd != fd) continue;
        int needed = f->process != getpid();
        f->process = 0;
        for (struct filled *other = filled; other < filled + 8; other++)
            if (other->process && !strcmp(other->name, f->name)) needed = 1;
        if (!needed) unlink(f->name);
    }
}

static int open_filled(const char *seen, const char *real, int flags) {
    struct filled *new = 0;
    char line[256] = "";
    if ((flags & O_ACCMODE) != O_RDONLY) return -1;
    for (struct filled *f = filled; f < filled + 8; f++)
        if (!f->process) new = f;
    if (!new) return -1;
    if (!strcmp(seen, "/etc/resolv.conf")) {
        extern uint32_t linux_name_server(void);
        uint32_t server = linux_name_server();
        if (server)
            snprintf(line, sizeof line, "nameserver %u.%u.%u.%u\n", server & 255, server >> 8 & 255,
                     server >> 16 & 255, server >> 24);
    } else if (!strcmp(seen, "/etc/mtab") || !strcmp(seen, "/proc/mounts")) {
        strcpy(line,
               "/dev/disk / deltafs rw 0 0\n"
               "proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0\n"
               "tmpfs /tmp tmpfs rw,nosuid,nodev 0 0\n");
    } else if (!strcmp(seen, "/etc/passwd") && getuid()) {
        extern size_t linux_user_name(char *out, size_t size);
        char user[32];
        user[linux_user_name(user, sizeof user - 1)] = 0;
        const char *home = getenv("HOME");
        snprintf(line, sizeof line, "%s:x:%d:%d::%s:/bin/bash\n", *user ? user : "user",
                 (int)getuid(), (int)getgid(), home ? home : "/");
    }
    if (!*line) return -1;
    const char *last = strrchr(seen, '/') + 1;
    snprintf(new->name, sizeof new->name, "/tmp/.linux-%d-%s", (int)getpid(), last);
    int copy = open(new->name, O_RDWR | O_CREAT | O_TRUNC, 0600);
    int old = open(real, O_RDONLY | O_CLOEXEC);
    char part[1024];
    ssize_t n;
    while (old >= 0 && copy >= 0 && (n = read(old, part, sizeof part)) > 0) write(copy, part, n);
    if (old >= 0) close(old);
    if (copy < 0) return -1;
    write(copy, line, strlen(line));
    lseek(copy, 0, SEEK_SET);
    if (flags & O_CLOEXEC) fcntl(copy, F_SETFD, FD_CLOEXEC);
    snprintf(new->seen, sizeof new->seen, "%s", seen);
    new->fd = copy;
    new->process = getpid();
    return copy;
}

/* /proc/self/maps, also with the number of this program: only this layer knows what is where. */
static int is_maps(const char *path) {
    char own[32];
    snprintf(own, sizeof own, "/proc/%d/maps", (int)getpid());
    return !strcmp(path, "/proc/self/maps") || !strcmp(path, own);
}

static long open_maps(int flags) {
    if ((flags & O_ACCMODE) != O_RDONLY) return -EACCES;
    int fd = memfd_create("maps", flags & O_CLOEXEC ? MFD_CLOEXEC : 0);
    if (fd < 0) return result(-1);
    write_maps(fd);
    lseek(fd, 0, SEEK_SET);
    return fd;
}

/* The descriptor that has a name in /proc or /dev, or -1. */
int named_descriptor(const char *path) {
    if ((uintptr_t)path < PAGE || (uintptr_t)path >= WIDE_END || *path != '/') return -1;
    char own[32];
    int length = snprintf(own, sizeof own, "/proc/%d/fd/", (int)getpid());
    const char *number = !strncmp(path, own, length)             ? path + length
                         : !strncmp(path, "/proc/self/fd/", 14) ? path + 14
                         : !strncmp(path, "/dev/fd/", 8)        ? path + 8
                                                                : "";
    if (!*number || strspn(number, "0123456789") != strlen(number)) return -1;
    return atoi(number);
}

/* The name of an open file or folder as programs see it. Everything else has none. */
int descriptor_name(int fd, char out[PATH_LENGTH]) {
    extern int __delta_file_name(int fd, char *out, size_t size);
    char name[PATH_LENGTH];
    struct folder *folder = folder_of(fd);
    if (folder) {
        snprintf(name, sizeof name, "%s", folder->path);
    } else {
        if (__delta_file_name(fd, name, sizeof name) < 0) return 0;
        show_tmp(name);
        for (struct filled *f = filled; f < filled + 8; f++)
            if (f->process && !strcmp(f->name, name)) strcpy(name, f->seen);
    }
    strcpy(out, seen_path(name));
    return 1;
}

/* Shared memory with a name, which has no file here. */
static const char *shared_name(const char *path) {
    int valid = (uintptr_t)path >= PAGE && (uintptr_t)path < WIDE_END;
    return valid && !strncmp(path, "/dev/shm/", 9) && path[9] ? path + 8 : 0;
}

int unlink_shared(const char *path) {
    const char *name = shared_name(path);
    return name ? shm_unlink(name) : 1;
}

long linux_open(int folder, const char *path, int flags, int mode) {
    int named = named_descriptor(path);
    char name[PATH_LENGTH];
    if (named >= 0 && (flags & (O_CREAT | O_EXCL)) == (O_CREAT | O_EXCL)) return -EEXIST;
    /* Opens the file once more, with other rights and from its beginning. systemd looks at a file
     * first and then gets it for writing this way. */
    if (named >= 0 && descriptor_name(named, name))
        return linux_open(AT_FDCWD, name, (flags & ~O_CREAT) | O_NOFOLLOW, 0);
    if (named >= 0) {
        int fd = fcntl(named, flags & O_CLOEXEC ? F_DUPFD_CLOEXEC : F_DUPFD, 0);
        if (fd < 0) return -ENOENT;
        if (is_memory(fd)) lseek(fd, 0, SEEK_SET);
        return fd;
    }
    const char *shared = shared_name(path);
    if (shared) {
        int fd = shm_open(shared, flags, mode);
        if (fd >= 0 && !(flags & O_CLOEXEC)) fcntl(fd, F_SETFD, 0);
        return result(fd);
    }
    enum { ONLY_PATH = 0x200000 };
    char real[PATH_LENGTH];
    if ((uintptr_t)path >= PAGE && (uintptr_t)path < WIDE_END && !strncmp(path, "/dev/pt", 7))
        return open_pty(path, flags);
    if (is_sound(path)) return open_sound(path, flags);
    if ((uintptr_t)path >= PAGE && (uintptr_t)path < WIDE_END && is_maps(path)) return open_maps(flags);
    long kind = find_file(folder, path, !(flags & O_NOFOLLOW), real);
    if (kind < 0) return kind;
    if (kind == LINK && !(flags & ONLY_PATH)) return -ELOOP;
    if (kind == FOLDER) {
        if ((flags & O_ACCMODE) != O_RDONLY || (flags & O_CREAT)) return -EISDIR;
        int fd = open("/dev/null", O_RDONLY | (flags & O_CLOEXEC));
        if (fd < 0) return result(-1);
        if (new_folder(fd, real)) return fd;
        close(fd);
        return -EMFILE;
    }
    if (flags & O_DIRECTORY) return kind == MISSING ? -ENOENT : -ENOTDIR;
    if (!strncmp(seen_path(real), "/etc/", 5)) {
        int filled = open_filled(seen_path(real), real, flags);
        if (filled >= 0) return filled;
    }
    return result(open(real, flags & ~(O_NOFOLLOW | ONLY_PATH), mode));
}

long linux_close(int fd) {
    /* Not a descriptor of the program, which may close all numbers there are. */
    if (memory_keeps(fd) || pty_keeps(fd) || events_keep(fd)) return -EBADF;
    struct folder *folder = folder_of(fd);
    if (folder) {
        if (folder->list) closedir(folder->list);
        folder->used = 0;
    }
    close_pty(fd);
    close_events(fd);
    close_sound(fd);
    close_drawing(fd);
    int error = close(fd);
    if (!error) close_filled(fd);
    return result(error);
}

/* Programs close with it all that a new program should not get. */
long linux_close_range(unsigned first, unsigned last, unsigned flags) {
    enum { UNSHARE = 2, ON_EXEC = 4, NUMBERS = 1024 };
    if (first > last || flags & ~(UNSHARE | ON_EXEC)) return -EINVAL;
    for (unsigned fd = first; fd <= last && fd < NUMBERS; fd++) {
        if (flags & ON_EXEC)
            fcntl(fd, F_SETFD, FD_CLOEXEC);
        else
            linux_close(fd);
    }
    return 0;
}

static long give_stat(int error, struct stat *info, struct linux_stat *out) {
    if (error) return result(-1);
    /* Our files have no rights of their own. All may be programs. */
    if (S_ISREG(info->st_mode)) info->st_mode |= 0111;
    struct linux_stat all = {
        .dev = info->st_dev,
        .ino = info->st_ino,
        .nlink = info->st_nlink,
        .mode = info->st_mode,
        .uid = info->st_uid,
        .gid = info->st_gid,
        .rdev = info->st_rdev,
        .size = info->st_size,
        .blksize = info->st_blksize,
        .blocks = info->st_blocks,
        .times = {info->st_atim.tv_sec, info->st_atim.tv_nsec, info->st_mtim.tv_sec,
                  info->st_mtim.tv_nsec, info->st_ctim.tv_sec, info->st_ctim.tv_nsec},
    };
    *out = all;
    return 0;
}

long linux_stat(int folder, const char *path, void *out, int flags) {
    enum { EMPTY_PATH = 0x1000 };
    struct stat info;
    char real[PATH_LENGTH];
    if ((flags & EMPTY_PATH) && (!path || !*path)) return linux_fstat(folder, out);
    int named = named_descriptor(path);
    if (named >= 0 && !(flags & AT_SYMLINK_NOFOLLOW)) return linux_fstat(named, out);
    if (sound_stat(path, &info)) return give_stat(0, &info, out);
    long kind = find_file(folder, path, !(flags & AT_SYMLINK_NOFOLLOW), real);
    if (kind < 0) return kind;
    int failed = stat(real, &info);
    if (!failed && kind == LINK) {
        char target[PATH_LENGTH];
        info.st_mode = S_IFLNK | 0777;
        info.st_size = read_target(real, target);
    }
    uint64_t number;
    if (!failed && has_two_names(real, &number)) {
        info.st_nlink = 2;
        info.st_ino = number;
    }
    return give_stat(failed, &info, out);
}

long linux_fstat(int fd, void *out) {
    struct stat info;
    struct folder *folder = folder_of(fd);
    int failed = folder ? stat(folder->path, &info) : fstat(fd, &info);
    return give_stat(failed, &info, out);
}

struct linux_dirent {
    uint64_t ino;
    int64_t next;
    uint16_t length;
    uint8_t type;
    char name[];
};

long linux_getdents(int fd, void *out, size_t size, int old) {
    struct folder *folder = folder_of(fd);
    if (!folder) return -ENOTDIR;
    if (!folder->list && !(folder->list = opendir(folder->path))) return result(-1);
    size_t done = 0;
    for (;;) {
        struct dirent *entry = folder->waiting ? folder->waiting : readdir(folder->list);
        folder->waiting = 0;
        if (!entry) return done;
        if (!is_listed(folder->path, entry->d_name)) continue;
        size_t name = strlen(entry->d_name) + 1;
        /* The old form has the type behind the name, in the last byte. */
        size_t begin = old ? offsetof(struct linux_dirent, type) : offsetof(struct linux_dirent, name);
        size_t length = (begin + name + old + 7) & ~7ul;
        if (done + length > size) {
            folder->waiting = entry;
            return done ? (long)done : -EINVAL;
        }
        struct linux_dirent *to = (struct linux_dirent *)((char *)out + done);
        to->ino = entry->d_ino ? entry->d_ino : 1;
        to->next = ++folder->number;
        to->length = length;
        /* Links are files too, so programs have to look. */
        enum { UNKNOWN = 0, DIRECTORY = 4 };
        *(old ? (uint8_t *)to + length - 1 : &to->type) =
            entry->d_type == DIRECTORY ? DIRECTORY : UNKNOWN;
        memcpy((char *)to + begin, entry->d_name, name);
        done += length;
    }
}

/* The place in a folder is the number of entries before it (`next` in the entries). */
long linux_seek(int fd, int64_t place, int from) {
    struct folder *folder = folder_of(fd);
    if (!folder) return result(lseek(fd, place, from));
    if (from == SEEK_CUR) place += folder->number;
    if ((from != SEEK_SET && from != SEEK_CUR) || place < 0) return -EINVAL;
    if (place && place == folder->number) return place;
    /* Reading from the beginning also finds what is new. */
    if (folder->list) closedir(folder->list);
    folder->waiting = 0;
    folder->number = 0;
    if (!(folder->list = opendir(folder->path))) return result(-1);
    while (folder->number < place) {
        struct dirent *entry = readdir(folder->list);
        if (!entry) break;
        folder->number += is_listed(folder->path, entry->d_name);
    }
    return place;
}

struct linux_termios {
    uint32_t flags[4];
    uint8_t line, letters[19];
};

long linux_ioctl(int fd, unsigned long request, void *argument) {
    enum { TCGETS = 0x5401, TCSETS = 0x5402, TCSETSF = 0x5404 };
    struct termios settings;
    struct linux_termios *theirs = argument;
    int known;
    long answer = pty_ioctl(fd, request, argument, &known);
    if (known) return answer;
    answer = sound_ioctl(fd, request, argument, &known);
    if (known) return answer;
    if (request >= TCSETS && request <= TCSETSF) {
        if (tcgetattr(fd, &settings)) return result(-1);
        settings.c_iflag = theirs->flags[0];
        settings.c_oflag = theirs->flags[1];
        settings.c_cflag = theirs->flags[2];
        settings.c_lflag = theirs->flags[3];
        memcpy(settings.c_cc, theirs->letters, sizeof theirs->letters);
        return result(tcsetattr(fd, request - TCSETS, &settings));
    }
    if (request == TCGETS) {
        if (tcgetattr(fd, &settings)) return result(-1);
        *theirs = (struct linux_termios){
            {settings.c_iflag, settings.c_oflag, settings.c_cflag, settings.c_lflag}, 0, {0}};
        memcpy(theirs->letters, settings.c_cc, sizeof theirs->letters);
        return 0;
    }
    return result(ioctl(fd, request, argument));
}

long linux_getcwd(char *out, size_t size) {
    char path[PATH_LENGTH];
    long error = current_folder(path);
    if (error) return error;
    const char *shown = seen_path(path);
    size_t length = strlen(shown) + 1;
    if (length > size) return -ERANGE;
    memcpy(out, shown, length);
    return length;
}
