/* Binary trees of <search.h> (libdelta-posix, LGPL-2.1-or-later). A treap: every node has a random
 * weight that is not smaller than those below it, which keeps the tree flat also for sorted keys. */
#include <search.h>
#include <stdlib.h>

struct node {
    const void *key;
    struct node *side[2];
    unsigned weight;
};
typedef int (*comparison)(const void *, const void *);

static unsigned random_weight(void)
{
    static unsigned last = 2463534242u;
    last ^= last << 13;
    last ^= last >> 17;
    last ^= last << 5;
    return last;
}

/* The child on `side` takes the place of its parent. */
static void rotate(struct node **place, int side)
{
    struct node *parent = *place, *child = parent->side[side];
    parent->side[side] = child->side[!side];
    child->side[!side] = parent;
    *place = child;
}

static struct node *insert(struct node **place, const void *key, comparison compare)
{
    struct node *node = *place, *found;
    int order;
    if (!node) {
        node = malloc(sizeof *node);
        if (node) {
            node->key = key;
            node->side[0] = node->side[1] = NULL;
            node->weight = random_weight();
            *place = node;
        }
        return node;
    }
    order = compare(key, node->key);
    if (order == 0) {
        return node;
    }
    found = insert(&node->side[order > 0], key, compare);
    if (found && node->side[order > 0]->weight > node->weight) {
        rotate(place, order > 0);
    }
    return found;
}

void *tsearch(const void *key, void **root, comparison compare)
{
    return root ? insert((struct node **)root, key, compare) : NULL;
}

void *tfind(const void *key, void *const *root, comparison compare)
{
    struct node *node = root ? *root : NULL;
    while (node) {
        int order = compare(key, node->key);
        if (order == 0) {
            break;
        }
        node = node->side[order > 0];
    }
    return node;
}

/* Returns the parent of the node that is gone, or something that is not NULL for the root. */
void *tdelete(const void *__restrict key, void **__restrict root, comparison compare)
{
    struct node **place = (struct node **)root, *parent = NULL, *node;
    if (!root) {
        return NULL;
    }
    for (;;) {
        int order;
        node = *place;
        if (!node) {
            return NULL;
        }
        order = compare(key, node->key);
        if (order == 0) {
            break;
        }
        parent = node;
        place = &node->side[order > 0];
    }
    while (node->side[0] && node->side[1]) {
        int side = node->side[1]->weight > node->side[0]->weight;
        rotate(place, side);
        parent = *place;
        place = &(*place)->side[!side];
    }
    *place = node->side[node->side[0] == NULL];
    free(node);
    return parent ? (void *)parent : (void *)root;
}

static void walk(const struct node *node, void (*visit)(const void *, VISIT, int), int depth)
{
    if (!node) {
        return;
    }
    if (!node->side[0] && !node->side[1]) {
        visit(node, leaf, depth);
        return;
    }
    visit(node, preorder, depth);
    walk(node->side[0], visit, depth + 1);
    visit(node, postorder, depth);
    walk(node->side[1], visit, depth + 1);
    visit(node, endorder, depth);
}

void twalk(const void *root, void (*visit)(const void *, VISIT, int))
{
    walk(root, visit, 0);
}

void tdestroy(void *root, void (*release)(void *))
{
    struct node *node = root;
    if (node) {
        tdestroy(node->side[0], release);
        tdestroy(node->side[1], release);
        release((void *)node->key);
        free(node);
    }
}
