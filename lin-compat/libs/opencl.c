/* libOpenCL.so.1 for programs made for Linux: OpenCL 1.2 of `libdelta-posix`. */
#include "stub.h"

CL_CALLS(STUB)

/* There are no extensions with functions. */
void *clGetExtensionFunctionAddress(const char *name) {
    (void)name;
    return 0;
}

void *clGetExtensionFunctionAddressForPlatform(void *platform, const char *name) {
    (void)platform, (void)name;
    return 0;
}

/* Of OpenCL 2.0, but many programs for 1.2 use it. */
void *clCreateCommandQueueWithProperties(void *context, void *device, const unsigned long *list,
                                         int *error) {
    typedef void *create(void *, void *, unsigned long, int *);
    enum { PROPERTIES = 0x1093, INVALID_VALUE = -30 };
    unsigned long properties = 0;
    for (; list && list[0]; list += 2) {
        if (list[0] != PROPERTIES) {
            if (error) *error = INVALID_VALUE;
            return 0;
        }
        properties = list[1];
    }
    return ((create *)clCreateCommandQueue)(context, device, properties, error);
}
