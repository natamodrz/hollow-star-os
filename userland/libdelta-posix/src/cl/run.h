/* Runs the code of kernels on all processors (LGPL-2.1-or-later). See clc.h for the code. */
#ifndef DELTA_CL_RUN_H
#define DELTA_CL_RUN_H

#include "clc.h"

typedef struct ClRun ClRun;

typedef struct {
    ClRun *code;
    uint8_t *memory;            /* all buffers of the context */
    uint32_t size;
    const uint32_t *uniforms;   /* those that the kernel has */
    uint32_t local_size;        /* bytes of local memory */
    int groups[3], local[3];
    uint32_t offset[3];
} ClJob;

ClRun *cl_run_make(const Clc *program, const ClKernel *kernel);
void cl_run_free(ClRun *code);
/* 0, 1 if an item used memory that is not there (that did nothing, or gave 0), or -1 without memory. */
int cl_run(const ClJob *job);
int cl_run_threads(void);

#endif
