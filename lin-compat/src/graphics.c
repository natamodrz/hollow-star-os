/* Pictures and computing for programs made for Linux: the libraries in `libs` send each call of
 * OpenGL ES and OpenCL here, and `libdelta-posix` does it, with the Mac of a virtual machine or with
 * the processors. All pointers stay as they are, because both are in one process; functions of the
 * program can be called back for the same reason. */
#include "linux.h"

#include <CL/opencl.h>
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include <errno.h>

#include "../libs/calls.h"

#ifdef __x86_64__

typedef void function(void);
/* Whole numbers go to 6 registers and then to the stack, others to 8 registers. With all of them
 * filled, a function finds its arguments where the caller put them, whatever they are. */
typedef long any_function(long, long, long, long, long, long, double, double, double, double, double,
                          double, double, double, long, long, long, long, long, long, long, long, long,
                          long);

static function *const functions[] = {
#define X(name) (function *)name,
    CL_CALLS(X) GL_CALLS(X) OWN_CALLS(X)
#undef X
};
_Static_assert(sizeof functions / sizeof *functions == CALL_COUNT, "one for each number");

long graphics_call(unsigned long number, const struct call_values *v) {
    if (number >= CALL_COUNT) return -ENOSYS;
    const long *a = v->whole, *s = v->stack;
    const double *r = v->real;
    return ((any_function *)functions[number])(a[0], a[1], a[2], a[3], a[4], a[5], r[0], r[1], r[2],
                                               r[3], r[4], r[5], r[6], r[7], s[0], s[1], s[2], s[3],
                                               s[4], s[5], s[6], s[7], s[8], s[9]);
}

#endif
