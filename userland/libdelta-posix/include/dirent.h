#ifndef _DIRENT_H
#define _DIRENT_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
#define DT_UNKNOWN 0
#define DT_DIR 4
#define DT_REG 8
struct dirent {
    uint64_t d_ino;
    unsigned char d_type;
    char d_name[256];
};
typedef struct __dir DIR;
DIR *opendir(const char *path);
struct dirent *readdir(DIR *dir);
/* Folders have no descriptors here: these fail with ENOTSUP. */
int dirfd(DIR *dir);
DIR *fdopendir(int fd);
int closedir(DIR *dir);
void rewinddir(DIR *dir);
int alphasort(const struct dirent **a, const struct dirent **b);
int scandir(const char *path, struct dirent ***list, int (*wanted)(const struct dirent *),
            int (*compare)(const struct dirent **, const struct dirent **));
#ifdef __cplusplus
}
#endif
#endif
