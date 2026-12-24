/* Whole folders at once: scandir and alphasort. */
#include <dirent.h>
#include <errno.h>
#include <grp.h>
#include <stdlib.h>
#include <string.h>

int alphasort(const struct dirent **a, const struct dirent **b) { return strcmp((*a)->d_name, (*b)->d_name); }

int scandir(const char *path, struct dirent ***list, int (*wanted)(const struct dirent *),
            int (*compare)(const struct dirent **, const struct dirent **)) {
    DIR *dir = opendir(path);
    if (!dir) return -1;
    struct dirent **all = NULL, *entry;
    size_t count = 0, room = 0;
    while ((entry = readdir(dir))) {
        if (wanted && !wanted(entry)) continue;
        if (count == room) {
            struct dirent **more = realloc(all, (room = room ? room * 2 : 16) * sizeof *all);
            if (!more) goto failed;
            all = more;
        }
        if (!(all[count] = malloc(sizeof *entry))) goto failed;
        *all[count++] = *entry;
    }
    closedir(dir);
    if (compare && count) qsort(all, count, sizeof *all, (int (*)(const void *, const void *))compare);
    *list = all;
    return (int)count;
failed:
    while (count) free(all[--count]);
    free(all);
    closedir(dir);
    errno = ENOMEM;
    return -1;
}

/* Every user is in one group. */
int getgrouplist(const char *user, gid_t group, gid_t *list, int *count) {
    (void)user;
    int room = *count;
    *count = 1;
    if (room < 1) return -1;
    list[0] = group;
    return 1;
}
