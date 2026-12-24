/* Binary trees (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _SEARCH_H
#define _SEARCH_H
#ifdef __cplusplus
extern "C" {
#endif
typedef enum { preorder, postorder, endorder, leaf } VISIT;
/* A node starts with the pointer to what the program keeps in it. */
void *tsearch(const void *key, void **root, int (*compare)(const void *, const void *));
void *tfind(const void *key, void *const *root, int (*compare)(const void *, const void *));
void *tdelete(const void *__restrict key, void **__restrict root,
              int (*compare)(const void *, const void *));
void twalk(const void *root, void (*visit)(const void *node, VISIT order, int depth));
void tdestroy(void *root, void (*release)(void *key));
#ifdef __cplusplus
}
#endif
#endif
