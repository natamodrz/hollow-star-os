/* Closures of libffi are code that is made while the program runs. Hollow Star OS never has memory
 * that is writable and executable, so there are none; libwayland only needs ffi_call. */
#include <ffi.h>

void *ffi_closure_alloc(size_t size, void **code) {
    (void)size;
    *code = NULL;
    return NULL;
}

void ffi_closure_free(void *closure) {
    (void)closure;
}
