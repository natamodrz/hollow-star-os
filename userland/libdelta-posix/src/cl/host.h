/* Lets the computer around a virtual machine compute (LGPL-2.1-or-later). The commands are in `host_3d`
 * of userland/delta-abi/src/lib.rs. Everything returns 0 if it does not answer any more. */
#ifndef DELTA_CL_HOST_H
#define DELTA_CL_HOST_H

#include "run.h"

int host_cl_open(void);
void host_cl_close(void);
const char *host_cl_name(void);
uint32_t host_cl_most(void);            /* bytes of memory that it gives */
int host_cl_memory(uint32_t size);      /* makes it, or makes it larger */
int host_cl_write(uint32_t at, const void *data, size_t size);
int host_cl_read(uint32_t at, void *data, size_t size);
int host_cl_fill(uint32_t at, size_t size, const void *pattern, uint32_t pattern_size);
int host_cl_copy(uint32_t from, uint32_t to, size_t size);
/* Its number, or 0. */
uint32_t host_cl_kernel(const Clc *program, const ClKernel *kernel);
int host_cl_forget(uint32_t number);
int host_cl_run(uint32_t number, const ClJob *job, int uniforms);
int host_cl_submit(void);
/* Waits. Then `faults` has 1 if a kernel used memory that is not there, 2 if one ran too
 * long, and 4 if one could not run. */
int host_cl_finish(uint32_t *faults);

#endif
