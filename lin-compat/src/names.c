/* Names of files. A program sees the files of its Linux system in `linux_root` first, and those of
 * our system where that has none, as in FreeBSD.
 *
 * Our file systems have no symbolic links. Here they are small files that start with `mark`, with
 * the target behind it, as Cygwin has them. Only this layer follows them, so the file server checks
 * the rights of the file that is really used. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define MOST_LINKS 40

const char *linux_root = "/user/linux";

static const char mark[] = "\177SYMLINK\n";
#define MARK (sizeof mark - 1)

/* Folders and links that were just used: every name is looked up part by part. */
static struct known {
    char seen[96], target[64], inside;
    enum kind kind;
    long until;
} known[128];

static long now_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

void forget_names(void) {
    memset(known, 0, sizeof known);
}

static struct known *place_of(const char *seen) {
    uint32_t hash = 2166136261u;
    for (const char *c = seen; *c; c++) hash = (hash ^ (uint8_t)*c) * 16777619u;
    return &known[hash % (sizeof known / sizeof *known)];
}

/* Whether `path` is `folder` or in it. */
static int is_in(const char *path, const char *folder) {
    size_t length = strlen(folder);
    return !strncmp(path, folder, length) && (!path[length] || path[length] == '/');
}

const char *seen_path(const char *real) {
    if (!is_in(real, linux_root)) return real;
    real += strlen(linux_root);
    return *real ? real : "/";
}

int read_target(const char *real, char target[PATH_LENGTH]) {
    char text[MARK + PATH_LENGTH];
    int fd = open(real, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    ssize_t n = read(fd, text, sizeof text);
    close(fd);
    if (n <= (ssize_t)MARK || n == sizeof text || memcmp(text, mark, MARK)) return 0;
    memcpy(target, text + MARK, n - MARK);
    target[n - MARK] = 0;
    return n - MARK;
}

static enum kind kind_of(const char *real, char target[PATH_LENGTH]) {
    struct stat info;
    if (stat(real, &info)) return MISSING;
    if (S_ISDIR(info.st_mode)) return FOLDER;
    if (!S_ISREG(info.st_mode) || info.st_size <= (long)MARK ||
        info.st_size >= (long)(MARK + PATH_LENGTH) || is_in(real, "/proc") || is_in(real, "/dev"))
        return OTHER;
    return read_target(real, target) ? LINK : OTHER;
}

/* Whether programs see a file of our system. With LINUX_FILES=own these are only the folder of the
 * user, what this layer brings, and the folders above them. It keeps programs from mixing up two
 * systems and is no protection: they could ask the kernel themselves. */
static int is_shown(const char *seen) {
    const char *wish = getenv("LINUX_FILES"), *home = getenv("HOME");
    if (!wish || strcmp(wish, "own")) return 1;
    return is_in(seen, OWN_FILES) || is_in(OWN_FILES, seen) ||
           (home && home[0] == '/' && home[1] && (is_in(seen, home) || is_in(home, seen)));
}

/* Whether a folder shows this entry, by the same rule. */
int is_listed(const char *folder, const char *name) {
    char seen[PATH_LENGTH];
    if (!strcmp(name, ".") || !strcmp(name, "..") || is_in(folder, linux_root)) return 1;
    if (is_in(folder, "/tmp") || is_in(folder, "/proc") || is_in(folder, "/dev")) return 1;
    snprintf(seen, sizeof seen, "%s/%s", strcmp(folder, "/") ? folder : "", name);
    return is_shown(seen);
}

/* What `seen` is, a name as the program knows it, without links in front of the last part. */
static enum kind look(const char *seen, char real[PATH_LENGTH], char target[PATH_LENGTH]) {
    struct known *entry = place_of(seen);
    int fresh = entry->kind != MISSING && !strcmp(entry->seen, seen) && now_ms() < entry->until;
    if (fresh) {
        snprintf(real, PATH_LENGTH, "%s%s", entry->inside ? linux_root : "", seen);
        strcpy(target, entry->target);
        return entry->kind;
    }
    /* Our C library gives every account its own /tmp, and only administrators change
     * `linux_root`. */
    int ours = is_in(seen, "/tmp") || is_in(seen, "/proc") || is_in(seen, "/dev");
    enum kind kind = MISSING;
    int inside = !ours;
    if (inside) {
        if (snprintf(real, PATH_LENGTH, "%s%s", linux_root, seen) >= PATH_LENGTH) return MISSING;
        kind = kind_of(real, target);
    }
    if (kind == MISSING) {
        inside = 0;
        snprintf(real, PATH_LENGTH, "%s", seen);
        /* libdelta-posix aliases /bin/sh and /bin/bash to /system/bin/bash; never expose that
         * alias to Linux programs (otherwise `apk add bash` tries to rename onto /system). */
        if ((ours || is_shown(seen)) && strcmp(seen, "/bin/sh") && strcmp(seen, "/bin/bash"))
            kind = kind_of(real, target);
    }
    if (kind != LINK) *target = 0;
    if ((kind == FOLDER || kind == LINK) && strlen(seen) < sizeof entry->seen &&
        strlen(target) < sizeof entry->target) {
        strcpy(entry->seen, seen);
        strcpy(entry->target, target);
        entry->inside = inside;
        entry->kind = kind;
        /* Other programs may change it. */
        entry->until = now_ms() + 1000;
    }
    return kind;
}

static void drop_last(char *seen) {
    char *slash = strrchr(seen, '/');
    if (slash) *slash = 0;
}

long find_file(int folder, const char *path, int follow, char real[PATH_LENGTH]) {
    char seen[PATH_LENGTH], target[PATH_LENGTH], rest[2 * PATH_LENGTH], next[2 * PATH_LENGTH];
    if ((uintptr_t)path < PAGE || (uintptr_t)path >= WIDE_END) return -EFAULT;
    if (!*path) return -ENOENT;
    /* `chmod` and others for an open file. */
    int named = follow ? named_descriptor(path) : -1;
    if (named >= 0 && descriptor_name(named, next)) path = next;
    if (strlen(path) >= PATH_LENGTH) return -ENAMETOOLONG;
    strcpy(rest, path);
    *seen = 0;
    if (*path == '/') {
        /* What the program got from us already. */
        if (is_in(path, linux_root)) strcpy(rest, seen_path(path));
    } else {
        long error = folder_path(folder, real);
        if (error) return error;
        strcpy(seen, seen_path(real));
        if (!strcmp(seen, "/")) *seen = 0;
    }
    int links = 0;
    enum kind kind = FOLDER;
    char *part = rest;
    for (;;) {
        part += strspn(part, "/");
        if (!*part) break;
        size_t length = strcspn(part, "/");
        char *after = part + length;
        int last = !after[strspn(after, "/")];
        int only_folder = *after == '/';
        if (length == 1 && part[0] == '.') {
            part = after;
            continue;
        }
        if (length == 2 && !strncmp(part, "..", 2)) {
            drop_last(seen);
            part = after;
            continue;
        }
        size_t before = strlen(seen);
        if (before + 1 + length >= PATH_LENGTH) return -ENAMETOOLONG;
        seen[before] = '/';
        memcpy(seen + before + 1, part, length);
        seen[before + 1 + length] = 0;
        kind = look(seen, real, target);
        if (kind == LINK && (!last || follow || only_folder)) {
            if (++links > MOST_LINKS) return -ELOOP;
            if (snprintf(next, sizeof next, "%s%s", target, after) >= (int)sizeof next)
                return -ENAMETOOLONG;
            if (*target == '/') *seen = 0;
            else drop_last(seen);
            strcpy(rest, next);
            part = rest;
            continue;
        }
        if (kind == MISSING && !last) return -ENOENT;
        if ((kind == OTHER || kind == LINK) && (!last || only_folder)) return -ENOTDIR;
        part = after;
    }
    if (!*seen) {
        strcpy(real, linux_root);
        return FOLDER;
    }
    kind = look(seen, real, target);
    if (kind == MISSING) {
        /* A new file goes where its folder is. */
        char name[PATH_LENGTH];
        strcpy(name, strrchr(seen, '/'));
        drop_last(seen);
        if (*seen) look(seen, real, target);
        else strcpy(real, linux_root);
        if (strlen(real) + strlen(name) >= PATH_LENGTH) return -ENAMETOOLONG;
        strcat(real, name);
    }
    return kind;
}

long linux_readlink(int folder, const char *path, char *out, size_t size) {
    char real[PATH_LENGTH], target[PATH_LENGTH];
    if (!strcmp(path, "/proc/self/exe")) {
        snprintf(target, sizeof target, "%s", seen_path(program_path));
    } else if (named_descriptor(path) < 0 || !descriptor_name(named_descriptor(path), target)) {
        long kind = find_file(folder, path, 0, real);
        if (kind < 0) return kind;
        if (kind == MISSING) return -ENOENT;
        if (kind != LINK || !read_target(real, target)) return -EINVAL;
    }
    size_t length = strlen(target);
    if (length > size) length = size;
    memcpy(out, target, length);
    return length;
}

long linux_symlink(const char *target, int folder, const char *path) {
    char real[PATH_LENGTH], text[MARK + PATH_LENGTH];
    size_t length = strlen(target);
    if (!length) return -ENOENT;
    if (length >= PATH_LENGTH) return -ENAMETOOLONG;
    long kind = find_file(folder, path, 0, real);
    if (kind < 0) return kind;
    if (kind != MISSING) return -EEXIST;
    int fd = open(real, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
    if (fd < 0) return result(-1);
    memcpy(text, mark, MARK);
    memcpy(text + MARK, target, length);
    long done = result(write(fd, text, MARK + length));
    if (close(fd) && done >= 0) done = result(-1);
    forget_names();
    return done < 0 ? done : 0;
}

/* The last file that got a second name, and its number. `groupadd` and others make a lock this way:
 * they have it when their file has two names afterwards. */
static struct {
    int process;
    uint64_t number;
    char names[2][PATH_LENGTH];
} linked;

/* One of the names is another file from now on, or none. */
static void forget_link(const char *real) {
    if (linked.process && (!strcmp(real, linked.names[0]) || !strcmp(real, linked.names[1])))
        linked.process = 0;
}

int has_two_names(const char *real, uint64_t *number) {
    if (linked.process != getpid()) return 0;
    if (strcmp(real, linked.names[0]) && strcmp(real, linked.names[1])) return 0;
    *number = linked.number;
    return 1;
}

/* Files have one name here, so another one is a copy. */
long linux_link(int from_folder, const char *from, int folder, const char *path, int follow) {
    char source[PATH_LENGTH], real[PATH_LENGTH], part[16384];
    long kind = find_file(from_folder, from, follow, source);
    if (kind < 0) return kind;
    if (kind == MISSING) return -ENOENT;
    if (kind == FOLDER) return -EPERM;
    kind = find_file(folder, path, 0, real);
    if (kind < 0) return kind;
    if (kind != MISSING) return -EEXIST;
    int in = open(source, O_RDONLY | O_CLOEXEC);
    if (in < 0) return result(-1);
    int out = open(real, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
    long done = out < 0 ? result(-1) : 0;
    while (!done) {
        ssize_t n = read(in, part, sizeof part);
        if (n < 0 || (n > 0 && write(out, part, n) != n)) done = result(-1);
        if (n <= 0) break;
    }
    close(in);
    if (out >= 0 && close(out) && !done) done = result(-1);
    if (done && out >= 0) unlink(real);
    struct stat info;
    if (!done && !stat(source, &info)) {
        linked.process = getpid();
        linked.number = info.st_ino;
        strcpy(linked.names[0], source);
        strcpy(linked.names[1], real);
    }
    return done;
}

long linux_unlink(int folder, const char *path, int remove_folder) {
    char real[PATH_LENGTH];
    int shared = unlink_shared(path);
    if (shared <= 0) return result(shared);
    long kind = find_file(folder, path, 0, real);
    if (kind < 0) return kind;
    if (kind == MISSING) return -ENOENT;
    if (remove_folder && kind != FOLDER) return -ENOTDIR;
    if (!remove_folder && kind == FOLDER) return -EISDIR;
    forget_names();
    forget_link(real);
    return result(remove_folder ? rmdir(real) : unlink(real));
}

long linux_rename(int from_folder, const char *from, int folder, const char *path, int flags) {
    enum { KEEP_OLD = 1 };
    char source[PATH_LENGTH], real[PATH_LENGTH];
    if (flags & ~KEEP_OLD) return -EINVAL;
    long kind = find_file(from_folder, from, 0, source);
    if (kind < 0) return kind;
    if (kind == MISSING) return -ENOENT;
    kind = find_file(folder, path, 0, real);
    if (kind < 0) return kind;
    if (kind != MISSING && (flags & KEEP_OLD)) return -EEXIST;
    forget_names();
    forget_link(source);
    forget_link(real);
    return result(rename(source, real));
}
