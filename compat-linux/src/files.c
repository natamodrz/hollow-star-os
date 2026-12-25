/* Files, folders and terminals. A program sees the files of its Linux system in `linux_root` first,
 * and those of our system where that has none, as in FreeBSD. */
#include "linux.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <termios.h>
#include <unistd.h>

#define FOLDERS 32

const char *linux_root = "/user/linux";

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

static int exists(const char *path) {
    struct stat info;
    return !stat(path, &info);
}

int real_path(int folder, const char *path, char out[PATH_LENGTH]) {
    if ((uintptr_t)path < PAGE || (uintptr_t)path >= USER_END) return -EFAULT;
    int length;
    if (path[0] != '/') {
        if (folder == AT_FDCWD) {
            length = snprintf(out, PATH_LENGTH, "%s", path);
        } else {
            struct folder *base = folder_of(folder);
            if (!base) return -ENOTDIR;
            length = snprintf(out, PATH_LENGTH, "%s/%s", base->path, path);
        }
        return length < PATH_LENGTH ? 0 : -ENAMETOOLONG;
    }
    /* Our C library gives every account its own, and only administrators change `linux_root`. */
    if (!strncmp(path, "/tmp", 4) && (!path[4] || path[4] == '/')) {
        length = snprintf(out, PATH_LENGTH, "%s", path);
        return length < PATH_LENGTH ? 0 : -ENAMETOOLONG;
    }
    size_t root = strlen(linux_root);
    /* What the program got from us already. */
    if (!strncmp(path, linux_root, root) && (!path[root] || path[root] == '/')) {
        length = snprintf(out, PATH_LENGTH, "%s", path);
        return length < PATH_LENGTH ? 0 : -ENAMETOOLONG;
    }
    length = snprintf(out, PATH_LENGTH, "%s%s", linux_root, path);
    if (length >= PATH_LENGTH) return -ENAMETOOLONG;
    if (!strcmp(path, "/")) return 0;
    if (exists(out)) return 0;
    if (exists(path)) {
        strcpy(out, path);
        return 0;
    }
    /* A new file goes where its folder is. */
    char *name = strrchr(out, '/');
    *name = 0;
    int inside = exists(out);
    *name = '/';
    if (!inside) strcpy(out, path);
    return 0;
}

long linux_open(int folder, const char *path, int flags, int mode) {
    char real[PATH_LENGTH];
    struct stat info;
    long error = real_path(folder, path, real);
    if (error) return error;
    if (!stat(real, &info) && S_ISDIR(info.st_mode)) {
        if ((flags & O_ACCMODE) != O_RDONLY) return -EISDIR;
        int fd = open("/dev/null", O_RDONLY | (flags & O_CLOEXEC));
        if (fd < 0) return result(-1);
        if (new_folder(fd, real)) return fd;
        close(fd);
        return -EMFILE;
    }
    if (flags & O_DIRECTORY) return exists(real) ? -ENOTDIR : -ENOENT;
    return result(open(real, flags, mode));
}

long linux_close(int fd) {
    struct folder *folder = folder_of(fd);
    if (folder) {
        if (folder->list) closedir(folder->list);
        folder->used = 0;
    }
    return result(close(fd));
}

struct linux_stat {
    uint64_t dev, ino, nlink;
    uint32_t mode, uid, gid, pad;
    uint64_t rdev;
    int64_t size, blksize, blocks;
    int64_t times[6], unused[3];
};

static long give_stat(int error, const struct stat *info, struct linux_stat *out) {
    if (error) return result(-1);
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
    long error = real_path(folder, path, real);
    if (error) return error;
    int failed = flags & AT_SYMLINK_NOFOLLOW ? lstat(real, &info) : stat(real, &info);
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

long linux_getdents(int fd, void *out, size_t size) {
    struct folder *folder = folder_of(fd);
    if (!folder) return -ENOTDIR;
    if (!folder->list && !(folder->list = opendir(folder->path))) return result(-1);
    size_t done = 0;
    for (;;) {
        struct dirent *entry = folder->waiting ? folder->waiting : readdir(folder->list);
        folder->waiting = 0;
        if (!entry) return done;
        size_t name = strlen(entry->d_name) + 1;
        size_t length = (offsetof(struct linux_dirent, name) + name + 7) & ~7ul;
        if (done + length > size) {
            folder->waiting = entry;
            return done ? (long)done : -EINVAL;
        }
        struct linux_dirent *to = (struct linux_dirent *)((char *)out + done);
        to->ino = entry->d_ino ? entry->d_ino : 1;
        to->next = ++folder->number;
        to->length = length;
        to->type = entry->d_type;
        memcpy(to->name, entry->d_name, name);
        done += length;
    }
}

struct linux_termios {
    uint32_t flags[4];
    uint8_t line, letters[19];
};

long linux_ioctl(int fd, unsigned long request, void *argument) {
    enum { TCGETS = 0x5401, TCSETS = 0x5402, TCSETSF = 0x5404 };
    struct termios settings;
    struct linux_termios *theirs = argument;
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
    if (!getcwd(path, sizeof path)) return result(-1);
    size_t root = strlen(linux_root);
    char *shown = path;
    if (!strncmp(path, linux_root, root) && (!path[root] || path[root] == '/')) shown += root;
    if (!*shown) shown = "/";
    size_t length = strlen(shown) + 1;
    if (length > size) return -ERANGE;
    memcpy(out, shown, length);
    return length;
}
