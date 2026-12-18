/* Emulated thread-local storage for C and C++ `thread_local` (libdelta-posix, LGPL-2.1-or-later).
 *
 * The kernel has no thread pointer for programs (no FS/GS base), so tools/delta-cc and
 * tools/delta-cxx compile with -femulated-tls: every access to a thread-local variable calls
 * __emutls_get_address with a control block the compiler made for that variable. Each variable
 * gets a number the first time any thread uses it; each thread keeps an array of its copies,
 * found through one pthread key, and makes a copy (from the initial value, or zeros) on first use.
 */
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct __emutls_control {
    size_t size;
    size_t align;
    union {
        uintptr_t index; /* 0 = no number yet; numbers start at 1 */
        void *address;
    } object;
    void *value; /* initial value, or NULL for zeros */
} __emutls_control;

typedef struct {
    size_t count;
    void *copies[]; /* copies[i] belongs to variable number i + 1 */
} emutls_array;

static pthread_key_t emutls_key;
static pthread_once_t emutls_once = PTHREAD_ONCE_INIT;
static uintptr_t emutls_last_index;

static void emutls_free(void *data)
{
    emutls_array *array = (emutls_array *)data;
    size_t i;
    if (!array) {
        return;
    }
    for (i = 0; i < array->count; i++) {
        if (array->copies[i]) {
            /* The pointer to the start of the allocation is kept just before the copy. */
            free(((void **)array->copies[i])[-1]);
        }
    }
    free(array);
}

static void emutls_init(void)
{
    pthread_key_create(&emutls_key, emutls_free);
}

static uintptr_t emutls_index(__emutls_control *control)
{
    uintptr_t index = __atomic_load_n(&control->object.index, __ATOMIC_ACQUIRE);
    if (index == 0) {
        uintptr_t mine = __atomic_add_fetch(&emutls_last_index, 1, __ATOMIC_ACQ_REL);
        uintptr_t expected = 0;
        if (__atomic_compare_exchange_n(&control->object.index, &expected, mine, 0,
                                        __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            index = mine;
        } else {
            index = expected; /* another thread numbered it first; `mine` stays unused */
        }
    }
    return index;
}

static void *emutls_new_copy(const __emutls_control *control)
{
    size_t align = control->align < sizeof(void *) ? sizeof(void *) : control->align;
    void *base = malloc(control->size + align + sizeof(void *));
    uintptr_t at;
    void *copy;
    if (!base) {
        abort();
    }
    at = ((uintptr_t)base + sizeof(void *) + align - 1) & ~(uintptr_t)(align - 1);
    copy = (void *)at;
    ((void **)copy)[-1] = base;
    if (control->value) {
        memcpy(copy, control->value, control->size);
    } else {
        memset(copy, 0, control->size);
    }
    return copy;
}

void *__emutls_get_address(__emutls_control *control)
{
    uintptr_t index;
    emutls_array *array;

    pthread_once(&emutls_once, emutls_init);
    index = emutls_index(control);
    array = (emutls_array *)pthread_getspecific(emutls_key);
    if (!array || array->count < index) {
        size_t count = index + 15;
        emutls_array *grown =
            (emutls_array *)realloc(array, sizeof(emutls_array) + count * sizeof(void *));
        size_t old = array ? array->count : 0;
        if (!grown) {
            abort();
        }
        memset(grown->copies + old, 0, (count - old) * sizeof(void *));
        grown->count = count;
        array = grown;
        pthread_setspecific(emutls_key, array);
    }
    if (!array->copies[index - 1]) {
        array->copies[index - 1] = emutls_new_copy(control);
    }
    return array->copies[index - 1];
}
