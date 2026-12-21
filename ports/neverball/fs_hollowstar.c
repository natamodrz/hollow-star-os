/* Files of Neverball on Hollow Star OS (GPL-3.0-or-later).
 *
 * The game has more than a thousand small files. Here they are one file, `data.pack`, which
 * pack.py makes: 8 bytes of magic, the number of files and the length of all names (u32), four
 * numbers for each file in the order of the names (where the name and the contents begin, bytes
 * there, bytes after zlib; the same two mean that it is not compressed), and the names, each with a
 * 0 behind it. Files that the game writes are normal files in the folder of the user, and come
 * before those in the pack.
 *
 * Functions return what those of PhysicsFS do, because that is what the rest of the game expects. */

#include <dirent.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <zlib.h>

#include "fs.h"
#include "dir.h"
#include "list.h"
#include "common.h"

struct entry { uint32_t name, start, packed, size; };

struct fs_file_s
{
    FILE          *file;     /* of the user, or the pack from `start` on */
    unsigned char *memory;   /* instead of a file: the whole contents */
    long           start, size, at;
    int            writes;
};

static char *base_dir, *write_dir, *pack_path;
static struct entry *entries;
static char *names;
static uint32_t count;

int fs_init(const char *argv0)
{
    base_dir = strdup(dir_name(argv0));
    return 1;
}

int fs_quit(void)
{
    free(base_dir);
    free(write_dir);
    free(pack_path);
    free(entries);
    free(names);
    base_dir = write_dir = pack_path = names = NULL;
    entries = NULL;
    count = 0;
    return 1;
}

const char *fs_error(void)         { return strerror(errno); }
const char *fs_base_dir(void)      { return base_dir; }
const char *fs_get_write_dir(void) { return write_dir; }

int fs_set_write_dir(const char *path)
{
    if (!dir_exists(path))
        return 0;
    free(write_dir);
    write_dir = strdup(path);
    return 1;
}

static int read_pack(FILE *file)
{
    char magic[8];
    uint32_t head[2], i;

    if (fread(magic, 8, 1, file) != 1 || memcmp(magic, "NBPACK1\n", 8) != 0 ||
        fread(head, 8, 1, file) != 1 || head[0] == 0 || head[0] > 100000 ||
        head[1] == 0 || head[1] > 10000000)
        return 0;
    entries = malloc(head[0] * sizeof (*entries));
    names   = malloc(head[1]);
    if (!entries || !names || fread(entries, sizeof (*entries), head[0], file) != head[0] ||
        fread(names, head[1], 1, file) != 1 || names[head[1] - 1] != 0)
        return 0;
    for (i = 0; i < head[0]; i++)
        if (entries[i].name >= head[1])
            return 0;
    count = head[0];
    return 1;
}

/* For the folder `x` this takes `x.pack`. The folder of the user is always read. */
int fs_add_path(const char *path)
{
    char *pack = concat_string(path, ".pack", NULL);
    FILE *file = entries ? NULL : fopen(pack, "rb");

    if (file && read_pack(file))
        pack_path = pack;
    else
        free(pack);
    if (file)
        fclose(file);
    return pack_path != NULL || dir_exists(path);
}

/*---------------------------------------------------------------------------*/

/* Names in the pack have no "./" or "/" in front. */
static const char *plain(const char *path)
{
    while (path[0] == '/' || (path[0] == '.' && (path[1] == '/' || path[1] == 0)))
        path++;
    return path;
}

/* The first file whose name is not before this one. */
static uint32_t first_from(const char *name)
{
    uint32_t low = 0, high = count;

    while (low < high)
    {
        uint32_t middle = (low + high) / 2;

        if (strcmp(names + entries[middle].name, name) < 0)
            low = middle + 1;
        else
            high = middle;
    }
    return low;
}

static const struct entry *find(const char *path)
{
    uint32_t i = first_from(plain(path));

    return i < count && strcmp(names + entries[i].name, plain(path)) == 0 ? &entries[i] : NULL;
}

static int add_name(List *items, const char *name, size_t length)
{
    char *copy = malloc(length + 1);

    if (!copy)
        return 0;
    memcpy(copy, name, length);
    copy[length] = 0;
    *items = list_cons(copy, *items);
    return 1;
}

static int has_name(List items, const char *name, size_t length)
{
    for (; items; items = items->next)
        if (strncmp(items->data, name, length) == 0 && ((char *) items->data)[length] == 0)
            return 1;
    return 0;
}

static int compare_names(const void *a, const void *b)
{
    return strcmp(*(char *const *) a, *(char *const *) b);
}

/* All names in a folder, sorted. */
static List list_files(const char *path)
{
    List items = NULL, at;
    char *folder = *plain(path) ? concat_string(plain(path), "/", NULL) : strdup("");
    size_t length = strlen(folder), number = 0, k;
    char **sorted;
    uint32_t i;

    if (write_dir)
    {
        char *real = path_join(write_dir, path);

        items = dir_list_files(real);
        free(real);
    }
    for (i = first_from(folder); i < count; i++)
    {
        const char *name = names + entries[i].name;
        size_t part;

        if (strncmp(name, folder, length) != 0)
            break;
        part = strcspn(name + length, "/");
        if (!has_name(items, name + length, part))
            add_name(&items, name + length, part);
    }
    free(folder);

    for (at = items; at; at = at->next)
        number++;
    if (number > 1 && (sorted = malloc(number * sizeof (*sorted))))
    {
        for (at = items, k = 0; at; at = at->next)
            sorted[k++] = at->data;
        qsort(sorted, number, sizeof (*sorted), compare_names);
        for (at = items, k = 0; at; at = at->next)
            at->data = sorted[k++];
        free(sorted);
    }
    return items;
}

Array fs_dir_scan(const char *path, int (*filter)(struct dir_item *))
{
    return dir_scan(path, filter, list_files, dir_list_free);
}

void fs_dir_free(Array items)
{
    dir_free(items);
}

/*---------------------------------------------------------------------------*/

static FILE *open_own(const char *path, const char *mode)
{
    FILE *file = NULL;

    if (write_dir)
    {
        char *real = path_join(write_dir, path);

        if (mode[0] == 'w' || file_exists(real))
            file = fopen(real, mode);
        free(real);
    }
    return file;
}

static int open_packed(fs_file fh, const struct entry *entry)
{
    FILE *file = fopen(pack_path, "rb");

    fh->size = entry->size;
    if (!file)
        return 0;
    if (fseek(file, entry->start, SEEK_SET) == 0)
    {
        unsigned char *packed;
        uLongf size = entry->size;

        if (entry->packed == entry->size)
        {
            fh->file  = file;
            fh->start = entry->start;
            return 1;
        }
        packed     = malloc(entry->packed);
        fh->memory = malloc(entry->size);
        if (packed && fh->memory && fread(packed, entry->packed, 1, file) == 1 &&
            uncompress(fh->memory, &size, packed, entry->packed) == Z_OK && size == entry->size)
        {
            free(packed);
            fclose(file);
            return 1;
        }
        free(packed);
        free(fh->memory);
        fh->memory = NULL;
    }
    fclose(file);
    return 0;
}

fs_file fs_open(const char *path, const char *mode)
{
    fs_file fh = calloc(1, sizeof (*fh));
    const struct entry *entry;

    if (!fh)
        return NULL;
    fh->writes = mode[0] == 'w';
    if ((fh->file = open_own(path, fh->writes ? "wb+" : "rb")))
    {
        fseek(fh->file, 0, SEEK_END);
        fh->size = ftell(fh->file);
        fseek(fh->file, 0, SEEK_SET);
        return fh;
    }
    if (!fh->writes && (entry = find(path)) && open_packed(fh, entry))
        return fh;
    free(fh);
    return NULL;
}

int fs_close(fs_file fh)
{
    int fine = !fh->file || fclose(fh->file) == 0;

    free(fh->memory);
    free(fh);
    return fine;
}

int fs_read(void *data, int size, int number, fs_file fh)
{
    long want = (long) size * number, left = fh->size - fh->at;

    if (size <= 0 || number <= 0)
        return 0;
    if (want > left)
        want = left / size * size;
    if (want <= 0)
        return 0;
    if (fh->memory)
        memcpy(data, fh->memory + fh->at, want);
    else
        want = (long) fread(data, 1, want, fh->file);
    fh->at += want;
    return (int) (want / size);
}

int fs_write(const void *data, int size, int number, fs_file fh)
{
    int done = fh->writes ? (int) fwrite(data, size, number, fh->file) : 0;

    fh->at += (long) done * size;
    if (fh->at > fh->size)
        fh->size = fh->at;
    return done;
}

int fs_flush(fs_file fh)
{
    return !fh->file || fflush(fh->file) == 0;
}

long fs_tell(fs_file fh)
{
    return fh->at;
}

int fs_seek(fs_file fh, long offset, int whence)
{
    long to = offset + (whence == SEEK_CUR ? fh->at : whence == SEEK_END ? fh->size : 0);

    if (to < 0 || to > fh->size || (fh->file && fseek(fh->file, fh->start + to, SEEK_SET) != 0))
        return 0;
    fh->at = to;
    return 1;
}

int fs_eof(fs_file fh)
{
    return fh->at >= fh->size;
}

int fs_length(fs_file fh)
{
    return (int) fh->size;
}

/*---------------------------------------------------------------------------*/

int fs_exists(const char *path)
{
    FILE *file = open_own(path, "rb");

    if (file)
        fclose(file);
    return file || find(path);
}

int fs_mkdir(const char *path)
{
    char *real = path_join(write_dir, path);
    int made = dir_make(real) == 0;

    free(real);
    return made;
}

int fs_remove(const char *path)
{
    char *real = path_join(write_dir, path);
    int gone = remove(real) == 0;

    free(real);
    return gone;
}
