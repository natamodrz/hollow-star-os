/* Environment variables, for C programs (libdelta-posix). The first ones come from the start
 * information; changed ones live in memory from malloc. */
#include <errno.h>
#include <stdlib.h>
#include <string.h>

extern char **environ;

static size_t count(void) {
    size_t n = 0;
    while (environ && environ[n]) n++;
    return n;
}

static char **find(const char *name, size_t len) {
    for (char **v = environ; v && *v; v++)
        if (!strncmp(*v, name, len) && (*v)[len] == '=') return v;
    return NULL;
}

char *getenv(const char *name) {
    char **v = find(name, strlen(name));
    return v ? *v + strlen(name) + 1 : NULL;
}

/* Our own array, so that it can grow. */
static int owned;

static int add(char *entry) {
    size_t n = count();
    char **list = malloc((n + 2) * sizeof(char *));
    if (!list) {
        errno = ENOMEM;
        return -1;
    }
    for (size_t i = 0; i < n; i++) list[i] = environ[i];
    list[n] = entry;
    list[n + 1] = NULL;
    if (owned) free(environ);
    environ = list;
    owned = 1;
    return 0;
}

int putenv(char *entry) {
    char *equals = strchr(entry, '=');
    if (!equals) return unsetenv(entry);
    char **v = find(entry, (size_t)(equals - entry));
    if (v) {
        *v = entry;
        return 0;
    }
    return add(entry);
}

int setenv(const char *name, const char *value, int replace) {
    size_t len = strlen(name);
    if (!len || strchr(name, '=')) {
        errno = EINVAL;
        return -1;
    }
    if (find(name, len) && !replace) return 0;
    char *entry = malloc(len + strlen(value) + 2);
    if (!entry) {
        errno = ENOMEM;
        return -1;
    }
    strcpy(entry, name);
    entry[len] = '=';
    strcpy(entry + len + 1, value);
    return putenv(entry);
}

int unsetenv(const char *name) {
    size_t len = strlen(name);
    char **v;
    while ((v = find(name, len)))
        for (; *v; v++) v[0] = v[1];
    return 0;
}
