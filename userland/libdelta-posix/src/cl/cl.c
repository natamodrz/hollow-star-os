/* OpenCL 1.2 (LGPL-2.1-or-later). There is one device: the graphics processor of the computer around
 * this virtual machine (host.c), or all processors (run.c).
 *
 * All buffers of a program are parts of one memory, so that an address is a number of bytes there.
 * Commands run in the order in which they come. The processor finishes each at once. */
#include <CL/cl.h>
#include <CL/cl_ext.h>
#include "host.h"
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

enum { MOST_GROUP = 256, MOST_LOCAL_BYTES = 32768, FIRST = 128, ALIGN = 128 };

/* What every object begins with. */
typedef struct { uint32_t kind; int refs, held; } Object;
enum { IS_PLATFORM = 0xC1000001, IS_DEVICE, IS_CONTEXT, IS_QUEUE, IS_MEM, IS_PROGRAM, IS_KERNEL, IS_EVENT };

struct _cl_platform_id { Object o; };
struct _cl_device_id { Object o; };
struct _cl_context { Object o; cl_context_properties properties[32]; int property_count; };
struct _cl_command_queue { Object o; cl_context context; cl_command_queue_properties properties; };
typedef struct Mapped { struct Mapped *next; void *at; size_t offset, size; int writes; void *own; } Mapped;
typedef struct Destroyed { struct Destroyed *next; void (*call)(cl_mem, void *); void *user; } Destroyed;
struct _cl_mem {
    Object o;
    cl_context context;
    cl_mem_flags flags;
    size_t size;
    uint32_t at;
    uint8_t *host;
    cl_mem parent;
    Mapped *maps;
    Destroyed *destroyed;
};
struct _cl_program {
    Object o;
    cl_context context;
    char *source, *options, *log;
    Clc *code;
    cl_build_status status;
    cl_program_binary_type type;
    uint32_t data;              /* where its constant variables are */
};
typedef struct { int set; size_t size; void *value; cl_mem mem; } Arg;
struct _cl_kernel {
    Object o;
    cl_program program;
    const ClKernel *code;
    ClRun *run;
    uint32_t host;
    Arg *args;
};
typedef struct Told { struct Told *next; int when; void (*call)(cl_event, cl_int, void *); void *user; } Told;
struct _cl_event {
    Object o;
    cl_context context;
    cl_command_queue queue;
    cl_command_type type;
    cl_int status;
    int profiled;
    cl_ulong times[4];
    Told *told;
};

static struct _cl_platform_id platform = { { IS_PLATFORM, 1, 0 } };
static struct _cl_device_id device = { { IS_DEVICE, 1, 0 } };

/* ---- Memory ---- */

typedef struct Part { struct Part *next; uint32_t at, size; } Part;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
#define LOCK pthread_mutex_lock(&lock)
#define UNLOCK pthread_mutex_unlock(&lock)
static struct {
    int ready, host;            /* host: 1 it computes, -1 it did, but does not answer any more */
    uint8_t *memory;            /* only without it */
    void *block;
    uint32_t size, most;
    Part *parts;                /* in use, in their order */
    int waits;                  /* commands that may not be finished */
    int warned;
} all;

static int only_processor;

static void prepare(void) {
    LOCK;
    if (!all.ready) {
        all.ready = 1;
        const char *software = getenv("LIBCL_ALWAYS_SOFTWARE");
        all.host = !only_processor && !(software && strcmp(software, "1") == 0) && host_cl_open();
        if (all.host) {
            all.most = host_cl_most();
        } else {
            long pages = sysconf(_SC_PHYS_PAGES), size = sysconf(_SC_PAGESIZE);
            uint64_t half = pages > 0 && size > 0 ? (uint64_t)pages * (uint64_t)size / 2 : 64u << 20;
            all.most = half > 256u << 20 ? 256u << 20 : half < 16u << 20 ? 16u << 20 : (uint32_t)half;
        }
        all.most &= ~(uint32_t)(ALIGN - 1);
    }
    UNLOCK;
}

static void warn(const char *text) {
    if (!(all.warned++)) fprintf(stderr, "OpenCL: %s\n", text);
}

/* The functions down to `finish_all` need the lock. */

static int alive(int fine) {
    if (!fine) {
        if (all.host == 1) warn("the graphics processor does not answer any more");
        all.host = -1;
    }
    return fine;
}

static int make_room(uint32_t size) {
    if (size <= all.size) return 1;
    uint32_t new = all.size ? all.size : 1 << 20;
    while (new < size) new = new > all.most / 2 ? all.most : new * 2;
    if (new > all.most) new = all.most;
    if (new < size) return 0;
    if (all.host) {
        if (!alive(host_cl_memory(new))) return 0;
    } else {
        void *block = malloc((size_t)new + ALIGN);
        if (!block && new > size) { new = size; block = malloc((size_t)new + ALIGN); }
        if (!block) return 0;
        uint8_t *memory = (uint8_t *)(((uintptr_t)block + ALIGN - 1) & ~(uintptr_t)(ALIGN - 1));
        if (all.size) memcpy(memory, all.memory, all.size);
        memset(memory + all.size, 0, new - all.size);
        free(all.block);
        all.block = block;
        all.memory = memory;
    }
    all.size = new;
    return 1;
}

/* Bytes in the memory, or 0. */
static uint32_t give_part(size_t size) {
    if (all.host < 0 || !size || size > all.most) return 0;
    uint32_t need = ((uint32_t)size + ALIGN - 1) & ~(uint32_t)(ALIGN - 1), at = FIRST;
    Part **p = &all.parts;
    for (; *p && (*p)->at - at < need; p = &(*p)->next) at = (*p)->at + (*p)->size;
    if (need > all.most || at > all.most - need || !make_room(at + need)) return 0;
    Part *new = malloc(sizeof *new);
    if (!new) return 0;
    *new = (Part){ *p, at, need };
    *p = new;
    return at;
}

static void take_part(uint32_t at) {
    for (Part **p = &all.parts; *p; p = &(*p)->next) {
        if ((*p)->at != at) continue;
        Part *old = *p;
        *p = old->next;
        free(old);
        return;
    }
}

static int put_bytes(uint32_t at, const void *data, size_t size) {
    if (all.host) { all.waits = 1; return all.host > 0 && alive(host_cl_write(at, data, size)); }
    memcpy(all.memory + at, data, size);
    return 1;
}
static int get_bytes(uint32_t at, void *data, size_t size) {
    if (all.host) return all.host > 0 && alive(host_cl_read(at, data, size));
    memcpy(data, all.memory + at, size);
    return 1;
}
static int copy_bytes(uint32_t from, uint32_t to, size_t size) {
    if (all.host) { all.waits = 1; return all.host > 0 && alive(host_cl_copy(from, to, size)); }
    memmove(all.memory + to, all.memory + from, size);
    return 1;
}
static int fill_bytes(uint32_t at, size_t size, const void *pattern, size_t each) {
    if (all.host) { all.waits = 1; return all.host > 0 && alive(host_cl_fill(at, size, pattern, (uint32_t)each)); }
    for (size_t i = 0; i < size; i += each) memcpy(all.memory + at + i, pattern, each);
    return 1;
}

static cl_int faults_of(uint32_t faults) {
    if (faults & 1) warn("a kernel used memory outside of its buffers");
    if (faults & 2) { warn("a kernel ran too long and was stopped"); return CL_OUT_OF_RESOURCES; }
    if (faults & 4) { warn("the graphics processor cannot take a kernel"); return CL_OUT_OF_RESOURCES; }
    return CL_SUCCESS;
}

static cl_int finish_all(void) {
    if (all.host < 0) return CL_DEVICE_NOT_AVAILABLE;
    if (!all.host || !all.waits) return CL_SUCCESS;
    uint32_t faults;
    all.waits = 0;
    if (!alive(host_cl_finish(&faults))) return CL_DEVICE_NOT_AVAILABLE;
    return faults_of(faults);
}

/* ---- Objects ---- */

static int is(const void *object, uint32_t kind) { return object && ((const Object *)object)->kind == kind; }
static cl_int answer(cl_int *to, cl_int error) { if (to) *to = error; return error; }
#define NEED(object, kind_, error) do { if (!is(object, kind_)) return error; } while (0)

static void *new_object(size_t size, uint32_t kind) {
    Object *o = calloc(1, size);
    if (o) *o = (Object){ kind, 1, 0 };
    return o;
}
static cl_int retain(void *object, uint32_t kind, cl_int error) {
    NEED(object, kind, error);
    __atomic_add_fetch(&((Object *)object)->refs, 1, __ATOMIC_RELAXED);
    return CL_SUCCESS;
}
/* Others in this library need it. */
static void hold(void *object) { __atomic_add_fetch(&((Object *)object)->held, 1, __ATOMIC_RELAXED); }

static cl_int give(size_t room, void *to, size_t *size_ret, const void *value, size_t size) {
    if (to && room < size) return CL_INVALID_VALUE;
    if (to && size) memcpy(to, value, size);
    if (size_ret) *size_ret = size;
    return CL_SUCCESS;
}
#define GIVE(T, x) do { T x_ = (T)(x); return give(param_value_size, param_value, param_value_size_ret, &x_, sizeof x_); } while (0)
#define GIVE_TEXT(x) do { const char *t_ = (x); return give(param_value_size, param_value, param_value_size_ret, t_, strlen(t_) + 1); } while (0)
#define INFO size_t param_value_size, void *param_value, size_t *param_value_size_ret

static void let_context(cl_context c);
static void let_mem(cl_mem m);
static void let_program(cl_program p);

/* Lets go one of both counts. True if nobody has it any more. */
static int let(void *object, int held) {
    Object *o = object;
    LOCK;
    if (held) o->held--; else o->refs--;
    int last = o->refs <= 0 && o->held <= 0;
    if (last) o->kind = 0;
    UNLOCK;
    return last;
}

/* ---- Platform and device ---- */

#define EXTENSIONS "cl_khr_global_int32_base_atomics cl_khr_global_int32_extended_atomics cl_khr_local_int32_base_atomics " \
                   "cl_khr_local_int32_extended_atomics cl_khr_byte_addressable_store"

cl_int clGetPlatformIDs(cl_uint num_entries, cl_platform_id *platforms, cl_uint *num_platforms) {
    if ((platforms && !num_entries) || (!platforms && !num_platforms)) return CL_INVALID_VALUE;
    if (platforms) platforms[0] = &platform;
    if (num_platforms) *num_platforms = 1;
    return CL_SUCCESS;
}

cl_int clGetPlatformInfo(cl_platform_id p, cl_platform_info what, INFO) {
    if (p && !is(p, IS_PLATFORM)) return CL_INVALID_PLATFORM;
    switch (what) {
    case CL_PLATFORM_PROFILE: GIVE_TEXT("FULL_PROFILE");
    case CL_PLATFORM_VERSION: GIVE_TEXT("OpenCL 1.2 Hollow Star OS");
    case CL_PLATFORM_NAME: GIVE_TEXT("Hollow Star OpenCL");
    case CL_PLATFORM_VENDOR: GIVE_TEXT("Hollow Star OS");
    case CL_PLATFORM_EXTENSIONS: GIVE_TEXT(EXTENSIONS);
    }
    return CL_INVALID_VALUE;
}

static cl_device_type type_of_device(void) { prepare(); return all.host ? CL_DEVICE_TYPE_GPU : CL_DEVICE_TYPE_CPU; }

cl_int clGetDeviceIDs(cl_platform_id p, cl_device_type type, cl_uint num_entries, cl_device_id *devices, cl_uint *num_devices) {
    if (p && !is(p, IS_PLATFORM)) return CL_INVALID_PLATFORM;
    if ((devices && !num_entries) || (!devices && !num_devices)) return CL_INVALID_VALUE;
    if (!type) return CL_INVALID_DEVICE_TYPE;
    prepare();
    if (num_devices) *num_devices = 0;
    /* The one device stands for both kinds, so that programs that want a graphics processor run too. */
    if (type != CL_DEVICE_TYPE_ALL && !(type & (CL_DEVICE_TYPE_DEFAULT | CL_DEVICE_TYPE_CPU | CL_DEVICE_TYPE_GPU))) return CL_DEVICE_NOT_FOUND;
    if (devices) devices[0] = &device;
    if (num_devices) *num_devices = 1;
    return CL_SUCCESS;
}

cl_int clGetDeviceInfo(cl_device_id d, cl_device_info what, INFO) {
    NEED(d, IS_DEVICE, CL_INVALID_DEVICE);
    prepare();
    char text[128];
    switch (what) {
    case CL_DEVICE_TYPE: GIVE(cl_device_type, type_of_device());
    case CL_DEVICE_VENDOR_ID: GIVE(cl_uint, 0x4853);
    case CL_DEVICE_MAX_COMPUTE_UNITS: GIVE(cl_uint, all.host ? 8 : cl_run_threads());
    case CL_DEVICE_MAX_WORK_ITEM_DIMENSIONS: GIVE(cl_uint, 3);
    case CL_DEVICE_MAX_WORK_GROUP_SIZE: GIVE(size_t, MOST_GROUP);
    case CL_DEVICE_MAX_WORK_ITEM_SIZES: {
        size_t sizes[3] = { MOST_GROUP, MOST_GROUP, MOST_GROUP };
        return give(param_value_size, param_value, param_value_size_ret, sizes, sizeof sizes);
    }
    case CL_DEVICE_PREFERRED_VECTOR_WIDTH_CHAR: case CL_DEVICE_PREFERRED_VECTOR_WIDTH_SHORT: case CL_DEVICE_PREFERRED_VECTOR_WIDTH_INT:
    case CL_DEVICE_PREFERRED_VECTOR_WIDTH_LONG: case CL_DEVICE_PREFERRED_VECTOR_WIDTH_FLOAT: case CL_DEVICE_NATIVE_VECTOR_WIDTH_CHAR:
    case CL_DEVICE_NATIVE_VECTOR_WIDTH_SHORT: case CL_DEVICE_NATIVE_VECTOR_WIDTH_INT: case CL_DEVICE_NATIVE_VECTOR_WIDTH_LONG:
    case CL_DEVICE_NATIVE_VECTOR_WIDTH_FLOAT: GIVE(cl_uint, 1);
    case CL_DEVICE_PREFERRED_VECTOR_WIDTH_DOUBLE: case CL_DEVICE_NATIVE_VECTOR_WIDTH_DOUBLE: case CL_DEVICE_PREFERRED_VECTOR_WIDTH_HALF:
    case CL_DEVICE_NATIVE_VECTOR_WIDTH_HALF: case CL_DEVICE_MAX_READ_IMAGE_ARGS: case CL_DEVICE_MAX_WRITE_IMAGE_ARGS:
    case CL_DEVICE_MAX_SAMPLERS: case CL_DEVICE_PARTITION_MAX_SUB_DEVICES: GIVE(cl_uint, 0);
    case CL_DEVICE_MAX_CLOCK_FREQUENCY: GIVE(cl_uint, 1000);
    case CL_DEVICE_ADDRESS_BITS: GIVE(cl_uint, 32);
    case CL_DEVICE_MAX_MEM_ALLOC_SIZE: GIVE(cl_ulong, all.most / 2);
    case CL_DEVICE_IMAGE2D_MAX_WIDTH: case CL_DEVICE_IMAGE2D_MAX_HEIGHT: case CL_DEVICE_IMAGE3D_MAX_WIDTH: case CL_DEVICE_IMAGE3D_MAX_HEIGHT:
    case CL_DEVICE_IMAGE3D_MAX_DEPTH: case CL_DEVICE_IMAGE_MAX_BUFFER_SIZE: case CL_DEVICE_IMAGE_MAX_ARRAY_SIZE: case CL_DEVICE_PRINTF_BUFFER_SIZE:
        GIVE(size_t, 0);
    case CL_DEVICE_IMAGE_SUPPORT: case CL_DEVICE_ERROR_CORRECTION_SUPPORT: GIVE(cl_bool, CL_FALSE);
    case CL_DEVICE_MAX_PARAMETER_SIZE: GIVE(size_t, 1024);
    case CL_DEVICE_MEM_BASE_ADDR_ALIGN: GIVE(cl_uint, ALIGN * 8);
    case CL_DEVICE_MIN_DATA_TYPE_ALIGN_SIZE: GIVE(cl_uint, ALIGN);
    case CL_DEVICE_SINGLE_FP_CONFIG: GIVE(cl_device_fp_config, CL_FP_INF_NAN | CL_FP_ROUND_TO_NEAREST);
    case CL_DEVICE_DOUBLE_FP_CONFIG: case CL_DEVICE_HALF_FP_CONFIG: GIVE(cl_device_fp_config, 0);
    case CL_DEVICE_GLOBAL_MEM_CACHE_TYPE: GIVE(cl_device_mem_cache_type, CL_READ_WRITE_CACHE);
    case CL_DEVICE_GLOBAL_MEM_CACHELINE_SIZE: GIVE(cl_uint, ALIGN);
    case CL_DEVICE_GLOBAL_MEM_CACHE_SIZE: GIVE(cl_ulong, 1 << 20);
    case CL_DEVICE_GLOBAL_MEM_SIZE: GIVE(cl_ulong, all.most);
    case CL_DEVICE_MAX_CONSTANT_BUFFER_SIZE: GIVE(cl_ulong, all.most / 2);
    case CL_DEVICE_MAX_CONSTANT_ARGS: GIVE(cl_uint, 64);
    case CL_DEVICE_LOCAL_MEM_TYPE: GIVE(cl_device_local_mem_type, all.host ? CL_LOCAL : CL_GLOBAL);
    case CL_DEVICE_LOCAL_MEM_SIZE: GIVE(cl_ulong, MOST_LOCAL_BYTES);
    case CL_DEVICE_PROFILING_TIMER_RESOLUTION: GIVE(size_t, 1000);
    case CL_DEVICE_ENDIAN_LITTLE: case CL_DEVICE_COMPILER_AVAILABLE: case CL_DEVICE_LINKER_AVAILABLE:
    case CL_DEVICE_PREFERRED_INTEROP_USER_SYNC: GIVE(cl_bool, CL_TRUE);
    case CL_DEVICE_HOST_UNIFIED_MEMORY: GIVE(cl_bool, !all.host);
    case CL_DEVICE_AVAILABLE: GIVE(cl_bool, all.host >= 0);
    case CL_DEVICE_EXECUTION_CAPABILITIES: GIVE(cl_device_exec_capabilities, CL_EXEC_KERNEL | CL_EXEC_NATIVE_KERNEL);
    case CL_DEVICE_QUEUE_PROPERTIES: GIVE(cl_command_queue_properties, CL_QUEUE_PROFILING_ENABLE | CL_QUEUE_OUT_OF_ORDER_EXEC_MODE_ENABLE);
    case CL_DEVICE_NAME:
        if (all.host) snprintf(text, sizeof text, "%s (Metal)", host_cl_name());
        else snprintf(text, sizeof text, "Processor (%d threads)", cl_run_threads());
        GIVE_TEXT(text);
    case CL_DEVICE_VENDOR: GIVE_TEXT("Hollow Star OS");
    case CL_DRIVER_VERSION: GIVE_TEXT("1.0");
    case CL_DEVICE_PROFILE: GIVE_TEXT("FULL_PROFILE");
    case CL_DEVICE_VERSION: GIVE_TEXT("OpenCL 1.2 Hollow Star OS");
    case CL_DEVICE_OPENCL_C_VERSION: GIVE_TEXT("OpenCL C 1.2 Hollow Star OS");
    case CL_DEVICE_EXTENSIONS: GIVE_TEXT(EXTENSIONS);
    case CL_DEVICE_BUILT_IN_KERNELS: GIVE_TEXT("");
    case CL_DEVICE_PLATFORM: GIVE(cl_platform_id, &platform);
    case CL_DEVICE_PARENT_DEVICE: GIVE(cl_device_id, NULL);
    case CL_DEVICE_PARTITION_PROPERTIES: case CL_DEVICE_PARTITION_TYPE: GIVE(cl_device_partition_property, 0);
    case CL_DEVICE_PARTITION_AFFINITY_DOMAIN: GIVE(cl_device_affinity_domain, 0);
    case CL_DEVICE_REFERENCE_COUNT: GIVE(cl_uint, 1);
    }
    return CL_INVALID_VALUE;
}

cl_int clCreateSubDevices(cl_device_id d, const cl_device_partition_property *p, cl_uint n, cl_device_id *out, cl_uint *count) {
    (void)p; (void)n; (void)out; (void)count;
    NEED(d, IS_DEVICE, CL_INVALID_DEVICE);
    return CL_DEVICE_PARTITION_FAILED;
}
cl_int clRetainDevice(cl_device_id d) { NEED(d, IS_DEVICE, CL_INVALID_DEVICE); return CL_SUCCESS; }
cl_int clReleaseDevice(cl_device_id d) { NEED(d, IS_DEVICE, CL_INVALID_DEVICE); return CL_SUCCESS; }

/* ---- Contexts and queues ---- */

typedef void (*Notify)(const char *, const void *, size_t, void *);

cl_context clCreateContext(const cl_context_properties *properties, cl_uint count, const cl_device_id *devices, Notify notify, void *user, cl_int *error) {
    (void)notify; (void)user;
    int n = 0;
    while (properties && properties[n]) {
        if (properties[n] != CL_CONTEXT_PLATFORM && properties[n] != CL_CONTEXT_INTEROP_USER_SYNC) { answer(error, CL_INVALID_PROPERTY); return NULL; }
        if (properties[n] == CL_CONTEXT_PLATFORM && !is((const void *)properties[n + 1], IS_PLATFORM)) { answer(error, CL_INVALID_PLATFORM); return NULL; }
        n += 2;
        if (n > 28) { answer(error, CL_INVALID_PROPERTY); return NULL; }
    }
    if (!count || !devices) { answer(error, CL_INVALID_VALUE); return NULL; }
    for (cl_uint i = 0; i < count; i++) if (!is(devices[i], IS_DEVICE)) { answer(error, CL_INVALID_DEVICE); return NULL; }
    prepare();
    if (all.host < 0) { answer(error, CL_DEVICE_NOT_AVAILABLE); return NULL; }
    cl_context c = new_object(sizeof *c, IS_CONTEXT);
    if (c && properties) { memcpy(c->properties, properties, (size_t)(n + 1) * sizeof *properties); c->property_count = n + 1; }
    answer(error, c ? CL_SUCCESS : CL_OUT_OF_HOST_MEMORY);
    return c;
}
cl_context clCreateContextFromType(const cl_context_properties *properties, cl_device_type type, Notify notify, void *user, cl_int *error) {
    cl_device_id d;
    cl_int e = clGetDeviceIDs(NULL, type, 1, &d, NULL);
    if (e) { answer(error, e); return NULL; }
    return clCreateContext(properties, 1, &d, notify, user, error);
}
static void let_context(cl_context c) { if (let(c, 1)) free(c); }
cl_int clRetainContext(cl_context c) { return retain(c, IS_CONTEXT, CL_INVALID_CONTEXT); }
cl_int clReleaseContext(cl_context c) {
    NEED(c, IS_CONTEXT, CL_INVALID_CONTEXT);
    if (let(c, 0)) free(c);
    return CL_SUCCESS;
}
cl_int clGetContextInfo(cl_context c, cl_context_info what, INFO) {
    NEED(c, IS_CONTEXT, CL_INVALID_CONTEXT);
    switch (what) {
    case CL_CONTEXT_REFERENCE_COUNT: GIVE(cl_uint, c->o.refs);
    case CL_CONTEXT_NUM_DEVICES: GIVE(cl_uint, 1);
    case CL_CONTEXT_DEVICES: GIVE(cl_device_id, &device);
    case CL_CONTEXT_PROPERTIES:
        return give(param_value_size, param_value, param_value_size_ret, c->properties, (size_t)c->property_count * sizeof(cl_context_properties));
    }
    return CL_INVALID_VALUE;
}

cl_command_queue clCreateCommandQueue(cl_context c, cl_device_id d, cl_command_queue_properties properties, cl_int *error) {
    cl_int e = !is(c, IS_CONTEXT) ? CL_INVALID_CONTEXT : !is(d, IS_DEVICE) ? CL_INVALID_DEVICE : properties > 3 ? CL_INVALID_VALUE : CL_SUCCESS;
    cl_command_queue q = e ? NULL : new_object(sizeof *q, IS_QUEUE);
    if (q) { q->context = c; q->properties = properties; hold(c); }
    answer(error, e ? e : q ? CL_SUCCESS : CL_OUT_OF_HOST_MEMORY);
    return q;
}
cl_int clRetainCommandQueue(cl_command_queue q) { return retain(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE); }
static void free_queue(cl_command_queue q) { let_context(q->context); free(q); }
cl_int clReleaseCommandQueue(cl_command_queue q) {
    NEED(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE);
    clFlush(q);
    if (let(q, 0)) free_queue(q);
    return CL_SUCCESS;
}
cl_int clGetCommandQueueInfo(cl_command_queue q, cl_command_queue_info what, INFO) {
    NEED(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE);
    switch (what) {
    case CL_QUEUE_CONTEXT: GIVE(cl_context, q->context);
    case CL_QUEUE_DEVICE: GIVE(cl_device_id, &device);
    case CL_QUEUE_REFERENCE_COUNT: GIVE(cl_uint, q->o.refs);
    case CL_QUEUE_PROPERTIES: GIVE(cl_command_queue_properties, q->properties);
    }
    return CL_INVALID_VALUE;
}

/* ---- Buffers ---- */

static int wrong_flags(cl_mem_flags f) {
    int ways = !!(f & CL_MEM_READ_WRITE) + !!(f & CL_MEM_WRITE_ONLY) + !!(f & CL_MEM_READ_ONLY);
    int host = !!(f & CL_MEM_HOST_WRITE_ONLY) + !!(f & CL_MEM_HOST_READ_ONLY) + !!(f & CL_MEM_HOST_NO_ACCESS);
    return ways > 1 || host > 1 || (f & ~(cl_mem_flags)0x3BF) || ((f & CL_MEM_USE_HOST_PTR) && (f & (CL_MEM_ALLOC_HOST_PTR | CL_MEM_COPY_HOST_PTR)));
}

cl_mem clCreateBuffer(cl_context c, cl_mem_flags flags, size_t size, void *host, cl_int *error) {
    cl_int e = CL_SUCCESS;
    if (!is(c, IS_CONTEXT)) e = CL_INVALID_CONTEXT;
    else if (wrong_flags(flags)) e = CL_INVALID_VALUE;
    else if (!size || size > all.most / 2) e = CL_INVALID_BUFFER_SIZE;
    else if (!host != !(flags & (CL_MEM_USE_HOST_PTR | CL_MEM_COPY_HOST_PTR))) e = CL_INVALID_HOST_PTR;
    if (e) { answer(error, e); return NULL; }
    cl_mem m = new_object(sizeof *m, IS_MEM);
    if (!m) { answer(error, CL_OUT_OF_HOST_MEMORY); return NULL; }
    if (!(flags & 7)) flags |= CL_MEM_READ_WRITE;
    m->context = c;
    m->flags = flags;
    m->size = size;
    LOCK;
    m->at = give_part(size);
    if (m->at && host && !put_bytes(m->at, host, size)) { take_part(m->at); m->at = 0; }
    UNLOCK;
    if (!m->at) { free(m); answer(error, all.host < 0 ? CL_DEVICE_NOT_AVAILABLE : CL_MEM_OBJECT_ALLOCATION_FAILURE); return NULL; }
    if (flags & CL_MEM_USE_HOST_PTR) m->host = host;
    hold(c);
    answer(error, CL_SUCCESS);
    return m;
}

cl_mem clCreateSubBuffer(cl_mem parent, cl_mem_flags flags, cl_buffer_create_type type, const void *info, cl_int *error) {
    const cl_buffer_region *r = info;
    cl_int e = CL_SUCCESS;
    if (!is(parent, IS_MEM) || parent->parent) e = CL_INVALID_MEM_OBJECT;
    else if (type != CL_BUFFER_CREATE_TYPE_REGION || !r || wrong_flags(flags) || r->origin > parent->size || r->size > parent->size - r->origin) e = CL_INVALID_VALUE;
    else if (!r->size) e = CL_INVALID_BUFFER_SIZE;
    else if (r->origin % ALIGN) e = CL_MISALIGNED_SUB_BUFFER_OFFSET;
    cl_mem m = e ? NULL : new_object(sizeof *m, IS_MEM);
    if (!m) { answer(error, e ? e : CL_OUT_OF_HOST_MEMORY); return NULL; }
    m->context = parent->context;
    m->flags = (flags & 7 ? flags : flags | (parent->flags & 7)) | (parent->flags & (CL_MEM_USE_HOST_PTR | CL_MEM_ALLOC_HOST_PTR | CL_MEM_COPY_HOST_PTR));
    m->size = r->size;
    m->at = parent->at + (uint32_t)r->origin;
    m->host = parent->host ? parent->host + r->origin : NULL;
    m->parent = parent;
    hold(parent);
    hold(m->context);
    answer(error, CL_SUCCESS);
    return m;
}

static void free_mem(cl_mem m) {
    for (Destroyed *d = m->destroyed, *next; d; d = next) { next = d->next; d->call(m, d->user); free(d); }
    for (Mapped *p = m->maps, *next; p; p = next) { next = p->next; if (p->own) free(p->at); free(p); }
    if (m->parent) let_mem(m->parent);
    else { LOCK; take_part(m->at); UNLOCK; }
    let_context(m->context);
    free(m);
}
static void let_mem(cl_mem m) { if (let(m, 1)) free_mem(m); }
cl_int clRetainMemObject(cl_mem m) { return retain(m, IS_MEM, CL_INVALID_MEM_OBJECT); }
cl_int clReleaseMemObject(cl_mem m) {
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    if (let(m, 0)) free_mem(m);
    return CL_SUCCESS;
}
cl_int clSetMemObjectDestructorCallback(cl_mem m, void (*call)(cl_mem, void *), void *user) {
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    Destroyed *d = call ? malloc(sizeof *d) : NULL;
    if (!d) return call ? CL_OUT_OF_HOST_MEMORY : CL_INVALID_VALUE;
    *d = (Destroyed){ m->destroyed, call, user };
    m->destroyed = d;
    return CL_SUCCESS;
}
cl_int clGetMemObjectInfo(cl_mem m, cl_mem_info what, INFO) {
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    cl_uint maps = 0;
    switch (what) {
    case CL_MEM_TYPE: GIVE(cl_mem_object_type, CL_MEM_OBJECT_BUFFER);
    case CL_MEM_FLAGS: GIVE(cl_mem_flags, m->flags);
    case CL_MEM_SIZE: GIVE(size_t, m->size);
    case CL_MEM_HOST_PTR: GIVE(void *, m->host);
    case CL_MEM_MAP_COUNT: for (Mapped *p = m->maps; p; p = p->next) maps++; GIVE(cl_uint, maps);
    case CL_MEM_REFERENCE_COUNT: GIVE(cl_uint, m->o.refs);
    case CL_MEM_CONTEXT: GIVE(cl_context, m->context);
    case CL_MEM_ASSOCIATED_MEMOBJECT: GIVE(cl_mem, m->parent);
    case CL_MEM_OFFSET: GIVE(size_t, m->parent ? m->at - m->parent->at : 0);
    }
    return CL_INVALID_VALUE;
}

/* Images are not supported, as CL_DEVICE_IMAGE_SUPPORT says. */
cl_mem clCreateImage(cl_context c, cl_mem_flags f, const cl_image_format *format, const cl_image_desc *desc, void *host, cl_int *error) {
    (void)c; (void)f; (void)format; (void)desc; (void)host;
    answer(error, CL_INVALID_OPERATION);
    return NULL;
}
cl_mem clCreateImage2D(cl_context c, cl_mem_flags f, const cl_image_format *format, size_t w, size_t h, size_t row, void *host, cl_int *error) {
    (void)w; (void)h; (void)row;
    return clCreateImage(c, f, format, NULL, host, error);
}
cl_int clGetSupportedImageFormats(cl_context c, cl_mem_flags f, cl_mem_object_type t, cl_uint n, cl_image_format *formats, cl_uint *count) {
    (void)f; (void)t; (void)n; (void)formats;
    NEED(c, IS_CONTEXT, CL_INVALID_CONTEXT);
    if (count) *count = 0;
    return CL_SUCCESS;
}
cl_sampler clCreateSampler(cl_context c, cl_bool n, cl_addressing_mode a, cl_filter_mode f, cl_int *error) {
    (void)c; (void)n; (void)a; (void)f;
    answer(error, CL_INVALID_OPERATION);
    return NULL;
}
cl_int clRetainSampler(cl_sampler s) { (void)s; return CL_INVALID_SAMPLER; }
cl_int clReleaseSampler(cl_sampler s) { (void)s; return CL_INVALID_SAMPLER; }

/* ---- Programs ---- */

/* A binary is this, the options, a 0 and the source: compiling is quick. */
static const char BINARY[] = "Hollow Star OpenCL 1\n";

static cl_program new_program(cl_context c, char *source, cl_int *error) {
    cl_program p = source ? new_object(sizeof *p, IS_PROGRAM) : NULL;
    if (!p) { free(source); answer(error, CL_OUT_OF_HOST_MEMORY); return NULL; }
    p->context = c;
    p->source = source;
    p->options = strdup("");
    p->log = strdup("");
    p->status = CL_BUILD_NONE;
    hold(c);
    answer(error, CL_SUCCESS);
    return p;
}

cl_program clCreateProgramWithSource(cl_context c, cl_uint count, const char **strings, const size_t *lengths, cl_int *error) {
    cl_int e = !is(c, IS_CONTEXT) ? CL_INVALID_CONTEXT : !count || !strings ? CL_INVALID_VALUE : CL_SUCCESS;
    size_t size = 1, at = 0;
    for (cl_uint i = 0; i < count && !e; i++) {
        if (!strings[i]) e = CL_INVALID_VALUE;
        else size += lengths && lengths[i] ? lengths[i] : strlen(strings[i]);
    }
    if (e) { answer(error, e); return NULL; }
    char *source = malloc(size);
    for (cl_uint i = 0; i < count && source; i++) {
        size_t n = lengths && lengths[i] ? lengths[i] : strlen(strings[i]);
        memcpy(source + at, strings[i], n);
        at += n;
    }
    if (source) source[at] = 0;
    return new_program(c, source, error);
}

cl_program clCreateProgramWithBinary(cl_context c, cl_uint count, const cl_device_id *devices, const size_t *lengths, const unsigned char **binaries,
                                     cl_int *status, cl_int *error) {
    if (!is(c, IS_CONTEXT)) { answer(error, CL_INVALID_CONTEXT); return NULL; }
    if (count != 1 || !devices || !lengths || !binaries || !binaries[0]) { answer(error, CL_INVALID_VALUE); return NULL; }
    size_t head = sizeof BINARY - 1, n = lengths[0];
    const char *b = (const char *)binaries[0];
    const char *source = n > head + 1 && !memcmp(b, BINARY, head) && !b[n - 1] ? memchr(b + head, 0, n - head - 1) : NULL;
    if (status) *status = source ? CL_SUCCESS : CL_INVALID_BINARY;
    if (!source) { answer(error, CL_INVALID_BINARY); return NULL; }
    cl_program p = new_program(c, strdup(source + 1), error);
    if (p) { free(p->options); p->options = strdup(b + head); }
    return p;
}
cl_program clCreateProgramWithBuiltInKernels(cl_context c, cl_uint n, const cl_device_id *d, const char *names, cl_int *error) {
    (void)c; (void)n; (void)d; (void)names;
    answer(error, CL_INVALID_VALUE);
    return NULL;
}

static void forget_code(cl_program p) {
    LOCK;
    if (p->data) take_part(p->data);
    p->data = 0;
    UNLOCK;
    clc_free(p->code);
    p->code = NULL;
}
static void free_program(cl_program p) {
    forget_code(p);
    let_context(p->context);
    free(p->source);
    free(p->options);
    free(p->log);
    free(p);
}
static void let_program(cl_program p) { if (let(p, 1)) free_program(p); }
cl_int clRetainProgram(cl_program p) { return retain(p, IS_PROGRAM, CL_INVALID_PROGRAM); }
cl_int clReleaseProgram(cl_program p) {
    NEED(p, IS_PROGRAM, CL_INVALID_PROGRAM);
    if (let(p, 0)) free_program(p);
    return CL_SUCCESS;
}

static cl_int build(cl_program p, const char *options, cl_program_binary_type type, cl_int failure) {
    if (p->o.held) return CL_INVALID_OPERATION;         /* it has kernels */
    forget_code(p);
    if (options) { free(p->options); p->options = strdup(options); }
    p->code = clc_compile(p->source, p->options);
    if (!p->code) return CL_OUT_OF_HOST_MEMORY;
    free(p->log);
    p->log = strdup(p->code->log);
    p->status = p->code->fine ? CL_BUILD_SUCCESS : CL_BUILD_ERROR;
    p->type = p->code->fine ? type : CL_PROGRAM_BINARY_TYPE_NONE;
    if (!p->code->fine) return failure;
    if (p->code->data_size) {
        LOCK;
        p->data = give_part((size_t)p->code->data_size);
        int fine = p->data && put_bytes(p->data, p->code->data, (size_t)p->code->data_size);
        UNLOCK;
        if (!fine) { p->status = CL_BUILD_ERROR; return CL_OUT_OF_RESOURCES; }
    }
    return CL_SUCCESS;
}

typedef void (*Built)(cl_program, void *);

static cl_int check_build(cl_program p, cl_uint count, const cl_device_id *devices, Built call, void *user) {
    NEED(p, IS_PROGRAM, CL_INVALID_PROGRAM);
    if (!devices != !count || (!call && user)) return CL_INVALID_VALUE;
    for (cl_uint i = 0; i < count; i++) NEED(devices[i], IS_DEVICE, CL_INVALID_DEVICE);
    return CL_SUCCESS;
}

cl_int clBuildProgram(cl_program p, cl_uint count, const cl_device_id *devices, const char *options, Built call, void *user) {
    cl_int e = check_build(p, count, devices, call, user);
    if (e) return e;
    e = build(p, options, CL_PROGRAM_BINARY_TYPE_EXECUTABLE, CL_BUILD_PROGRAM_FAILURE);
    if (call) call(p, user);
    return e;
}
cl_int clCompileProgram(cl_program p, cl_uint count, const cl_device_id *devices, const char *options, cl_uint headers, const cl_program *header,
                        const char **names, Built call, void *user) {
    cl_int e = check_build(p, count, devices, call, user);
    (void)header; (void)names;
    if (e) return e;
    if (headers) return CL_INVALID_OPERATION;
    e = build(p, options, CL_PROGRAM_BINARY_TYPE_COMPILED_OBJECT, CL_COMPILE_PROGRAM_FAILURE);
    if (call) call(p, user);
    return e;
}
/* The sources behind each other are one program. */
cl_program clLinkProgram(cl_context c, cl_uint count, const cl_device_id *devices, const char *options, cl_uint inputs, const cl_program *input,
                         Built call, void *user, cl_int *error) {
    (void)count; (void)devices;
    if (!is(c, IS_CONTEXT)) { answer(error, CL_INVALID_CONTEXT); return NULL; }
    if (!inputs || !input) { answer(error, CL_INVALID_VALUE); return NULL; }
    size_t size = 1;
    for (cl_uint i = 0; i < inputs; i++) {
        if (!is(input[i], IS_PROGRAM)) { answer(error, CL_INVALID_PROGRAM); return NULL; }
        size += strlen(input[i]->source) + 1;
    }
    char *source = calloc(1, size);
    for (cl_uint i = 0; i < inputs && source; i++) strcat(strcat(source, input[i]->source), "\n");
    cl_program p = new_program(c, source, error);
    if (!p) return NULL;
    char *flags = malloc(strlen(input[0]->options) + strlen(options ? options : "") + 2);
    if (flags) { strcat(strcat(strcpy(flags, input[0]->options), " "), options ? options : ""); }
    answer(error, build(p, flags, CL_PROGRAM_BINARY_TYPE_EXECUTABLE, CL_LINK_PROGRAM_FAILURE));
    free(flags);
    if (call) call(p, user);
    return p;
}
cl_int clUnloadPlatformCompiler(cl_platform_id p) { NEED(p, IS_PLATFORM, CL_INVALID_PLATFORM); return CL_SUCCESS; }
cl_int clUnloadCompiler(void) { return CL_SUCCESS; }

static size_t binary_size(cl_program p) { return sizeof BINARY - 1 + strlen(p->options) + 1 + strlen(p->source) + 1; }

cl_int clGetProgramInfo(cl_program p, cl_program_info what, INFO) {
    NEED(p, IS_PROGRAM, CL_INVALID_PROGRAM);
    switch (what) {
    case CL_PROGRAM_REFERENCE_COUNT: GIVE(cl_uint, p->o.refs);
    case CL_PROGRAM_CONTEXT: GIVE(cl_context, p->context);
    case CL_PROGRAM_NUM_DEVICES: GIVE(cl_uint, 1);
    case CL_PROGRAM_DEVICES: GIVE(cl_device_id, &device);
    case CL_PROGRAM_SOURCE: GIVE_TEXT(p->source);
    case CL_PROGRAM_BINARY_SIZES: GIVE(size_t, binary_size(p));
    case CL_PROGRAM_BINARIES:
        if (param_value) {
            if (param_value_size < sizeof(char *)) return CL_INVALID_VALUE;
            char *to = ((char **)param_value)[0];
            if (to) {
                memcpy(to, BINARY, sizeof BINARY - 1);
                to += sizeof BINARY - 1;
                strcpy(to, p->options);
                strcpy(to + strlen(to) + 1, p->source);
            }
        }
        if (param_value_size_ret) *param_value_size_ret = sizeof(char *);
        return CL_SUCCESS;
    }
    if (what != CL_PROGRAM_NUM_KERNELS && what != CL_PROGRAM_KERNEL_NAMES) return CL_INVALID_VALUE;
    if (!p->code || !p->code->fine) return CL_INVALID_PROGRAM_EXECUTABLE;
    if (what == CL_PROGRAM_NUM_KERNELS) GIVE(size_t, p->code->kernel_count);
    size_t size = 1;
    for (int i = 0; i < p->code->kernel_count; i++) size += strlen(p->code->kernels[i].name) + 1;
    char *names = calloc(1, size);
    if (!names) return CL_OUT_OF_HOST_MEMORY;
    for (int i = 0; i < p->code->kernel_count; i++) strcat(i ? strcat(names, ";") : names, p->code->kernels[i].name);
    cl_int e = give(param_value_size, param_value, param_value_size_ret, names, strlen(names) + 1);
    free(names);
    return e;
}
cl_int clGetProgramBuildInfo(cl_program p, cl_device_id d, cl_program_build_info what, INFO) {
    NEED(p, IS_PROGRAM, CL_INVALID_PROGRAM);
    NEED(d, IS_DEVICE, CL_INVALID_DEVICE);
    switch (what) {
    case CL_PROGRAM_BUILD_STATUS: GIVE(cl_build_status, p->status);
    case CL_PROGRAM_BUILD_OPTIONS: GIVE_TEXT(p->options);
    case CL_PROGRAM_BUILD_LOG: GIVE_TEXT(p->log);
    case CL_PROGRAM_BINARY_TYPE: GIVE(cl_program_binary_type, p->type);
    }
    return CL_INVALID_VALUE;
}

/* ---- Kernels ---- */

static cl_kernel new_kernel(cl_program p, const ClKernel *code) {
    cl_kernel k = new_object(sizeof *k, IS_KERNEL);
    Arg *args = calloc((size_t)code->arg_count + 1, sizeof *args);
    if (!k || !args) { free(k); free(args); return NULL; }
    k->program = p;
    k->code = code;
    k->args = args;
    hold(p);
    return k;
}

cl_kernel clCreateKernel(cl_program p, const char *name, cl_int *error) {
    cl_int e = !is(p, IS_PROGRAM) ? CL_INVALID_PROGRAM : !name ? CL_INVALID_VALUE : !p->code || !p->code->fine ? CL_INVALID_PROGRAM_EXECUTABLE : CL_SUCCESS;
    cl_kernel k = NULL;
    if (!e) {
        const ClKernel *found = NULL;
        for (int i = 0; i < p->code->kernel_count; i++) if (!strcmp(p->code->kernels[i].name, name)) found = &p->code->kernels[i];
        if (!found) e = CL_INVALID_KERNEL_NAME;
        else if (!(k = new_kernel(p, found))) e = CL_OUT_OF_HOST_MEMORY;
    }
    answer(error, e);
    return k;
}
cl_int clCreateKernelsInProgram(cl_program p, cl_uint count, cl_kernel *kernels, cl_uint *count_ret) {
    NEED(p, IS_PROGRAM, CL_INVALID_PROGRAM);
    if (!p->code || !p->code->fine) return CL_INVALID_PROGRAM_EXECUTABLE;
    cl_uint n = (cl_uint)p->code->kernel_count;
    if (kernels && count < n) return CL_INVALID_VALUE;
    for (cl_uint i = 0; i < n && kernels; i++) if (!(kernels[i] = new_kernel(p, &p->code->kernels[i]))) return CL_OUT_OF_HOST_MEMORY;
    if (count_ret) *count_ret = n;
    return CL_SUCCESS;
}
cl_int clRetainKernel(cl_kernel k) { return retain(k, IS_KERNEL, CL_INVALID_KERNEL); }
cl_int clReleaseKernel(cl_kernel k) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    if (!let(k, 0)) return CL_SUCCESS;
    for (int i = 0; i < k->code->arg_count; i++) { free(k->args[i].value); if (k->args[i].mem) let_mem(k->args[i].mem); }
    LOCK;
    if (k->host && all.host == 1) alive(host_cl_forget(k->host));
    UNLOCK;
    cl_run_free(k->run);
    free(k->args);
    let_program(k->program);
    free(k);
    return CL_SUCCESS;
}

cl_int clSetKernelArg(cl_kernel k, cl_uint index, size_t size, const void *value) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    if (index >= (cl_uint)k->code->arg_count) return CL_INVALID_ARG_INDEX;
    const ClArg *a = &k->code->args[index];
    Arg *to = &k->args[index];
    if (a->kind == ARG_LOCAL) {
        if (value) return CL_INVALID_ARG_VALUE;
        if (!size) return CL_INVALID_ARG_SIZE;
        to->size = size;
    } else if (a->kind == ARG_VALUE) {
        /* A `size_t` of the device has 32 bits, but many programs give one of theirs. */
        if (size != (size_t)a->size) return CL_INVALID_ARG_SIZE;
        if (!value) return CL_INVALID_ARG_VALUE;
        if (!to->value && !(to->value = malloc(size + 4))) return CL_OUT_OF_HOST_MEMORY;
        memcpy(to->value, value, size);
    } else {
        if (size != sizeof(cl_mem)) return CL_INVALID_ARG_SIZE;
        cl_mem m = value ? *(const cl_mem *)value : NULL, old = to->mem;
        if (m && !is(m, IS_MEM)) return CL_INVALID_MEM_OBJECT;
        if (m) hold(m);
        to->mem = m;
        if (old) let_mem(old);
    }
    to->set = 1;
    return CL_SUCCESS;
}

cl_int clGetKernelInfo(cl_kernel k, cl_kernel_info what, INFO) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    char text[80] = "";
    switch (what) {
    case CL_KERNEL_FUNCTION_NAME: GIVE_TEXT(k->code->name);
    case CL_KERNEL_NUM_ARGS: GIVE(cl_uint, k->code->arg_count);
    case CL_KERNEL_REFERENCE_COUNT: GIVE(cl_uint, k->o.refs);
    case CL_KERNEL_CONTEXT: GIVE(cl_context, k->program->context);
    case CL_KERNEL_PROGRAM: GIVE(cl_program, k->program);
    case CL_KERNEL_ATTRIBUTES:
        if (k->code->fixed[0]) snprintf(text, sizeof text, "reqd_work_group_size(%d,%d,%d)", k->code->fixed[0], k->code->fixed[1], k->code->fixed[2]);
        GIVE_TEXT(text);
    }
    return CL_INVALID_VALUE;
}
cl_int clGetKernelArgInfo(cl_kernel k, cl_uint index, cl_kernel_arg_info what, INFO) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    if (index >= (cl_uint)k->code->arg_count) return CL_INVALID_ARG_INDEX;
    const ClArg *a = &k->code->args[index];
    switch (what) {
    case CL_KERNEL_ARG_ADDRESS_QUALIFIER:
        GIVE(cl_kernel_arg_address_qualifier, a->kind == ARG_GLOBAL ? CL_KERNEL_ARG_ADDRESS_GLOBAL : a->kind == ARG_CONSTANT ? CL_KERNEL_ARG_ADDRESS_CONSTANT
             : a->kind == ARG_LOCAL ? CL_KERNEL_ARG_ADDRESS_LOCAL : CL_KERNEL_ARG_ADDRESS_PRIVATE);
    case CL_KERNEL_ARG_ACCESS_QUALIFIER: GIVE(cl_kernel_arg_access_qualifier, CL_KERNEL_ARG_ACCESS_NONE);
    case CL_KERNEL_ARG_TYPE_NAME: GIVE_TEXT(a->type);
    case CL_KERNEL_ARG_TYPE_QUALIFIER: GIVE(cl_kernel_arg_type_qualifier, a->kind == ARG_VALUE ? 0 : a->access);
    case CL_KERNEL_ARG_NAME: GIVE_TEXT(a->name);
    }
    return CL_INVALID_VALUE;
}
static size_t local_bytes(cl_kernel k) {
    size_t size = (size_t)k->code->local_size;
    for (int i = 0; i < k->code->arg_count; i++) if (k->code->args[i].kind == ARG_LOCAL && k->args[i].set) size = ((size + 15) & ~(size_t)15) + k->args[i].size;
    return size;
}
cl_int clGetKernelWorkGroupInfo(cl_kernel k, cl_device_id d, cl_kernel_work_group_info what, INFO) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    if (d && !is(d, IS_DEVICE)) return CL_INVALID_DEVICE;
    switch (what) {
    case CL_KERNEL_WORK_GROUP_SIZE: GIVE(size_t, MOST_GROUP);
    case CL_KERNEL_COMPILE_WORK_GROUP_SIZE: {
        size_t sizes[3] = { (size_t)k->code->fixed[0], (size_t)k->code->fixed[1], (size_t)k->code->fixed[2] };
        return give(param_value_size, param_value, param_value_size_ret, sizes, sizeof sizes);
    }
    case CL_KERNEL_LOCAL_MEM_SIZE: GIVE(cl_ulong, k->code->needs_local ? local_bytes(k) : 0);
    case CL_KERNEL_PREFERRED_WORK_GROUP_SIZE_MULTIPLE: GIVE(size_t, all.host ? 32 : 16);
    case CL_KERNEL_PRIVATE_MEM_SIZE: GIVE(cl_ulong, k->code->private_size);
    }
    return CL_INVALID_VALUE;
}

/* ---- Events ---- */

static cl_ulong nanoseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (cl_ulong)now.tv_sec * 1000000000u + (cl_ulong)now.tv_nsec;
}

static cl_int check_waits(cl_command_queue q, cl_uint count, const cl_event *events) {
    NEED(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE);
    if (!events != !count) return CL_INVALID_EVENT_WAIT_LIST;
    for (cl_uint i = 0; i < count; i++) {
        NEED(events[i], IS_EVENT, CL_INVALID_EVENT_WAIT_LIST);
        cl_int status = events[i]->status;
        if (status < 0) return CL_EXEC_STATUS_ERROR_FOR_EVENTS_IN_WAIT_LIST;
        /* Commands run at once, so nothing can wait for an event that this program completes later. */
        if (events[i]->type == CL_COMMAND_USER && status != CL_COMPLETE) return CL_INVALID_OPERATION;
    }
    return CL_SUCCESS;
}

/* Ends a command that began at `start`. */
static cl_int ended(cl_command_queue q, cl_command_type type, cl_ulong start, cl_int error, cl_event *event) {
    int profiled = (q->properties & CL_QUEUE_PROFILING_ENABLE) != 0;
    if (!error && event && profiled) { LOCK; error = finish_all(); UNLOCK; }
    if (error || !event) return error;
    cl_event e = new_object(sizeof *e, IS_EVENT);
    if (!e) return CL_OUT_OF_HOST_MEMORY;
    e->context = q->context;
    e->queue = q;
    e->type = type;
    e->status = all.host && all.waits ? CL_SUBMITTED : CL_COMPLETE;
    e->profiled = profiled;
    e->times[0] = e->times[1] = e->times[2] = start;
    e->times[3] = nanoseconds();
    /* The clock may be coarse, and programs divide by this. */
    if (e->times[3] <= start) e->times[3] = start + 1000;
    hold(q);
    *event = e;
    return CL_SUCCESS;
}

static void tell(cl_event e) {
    for (;;) {
        LOCK;
        Told **p = &e->told, *t = NULL;
        cl_int status = e->status;
        for (; *p; p = &(*p)->next) if (status <= (*p)->when) { t = *p; *p = t->next; break; }
        UNLOCK;
        if (!t) return;
        t->call(e, status < 0 ? status : t->when, t->user);
        free(t);
    }
}

static cl_int wait_for(cl_event e) {
    if (e->type == CL_COMMAND_USER) {
        struct timespec short_time = { 0, 1000000 };
        while (__atomic_load_n(&e->status, __ATOMIC_ACQUIRE) > 0) nanosleep(&short_time, NULL);
        return CL_SUCCESS;
    }
    if (e->status <= 0) return CL_SUCCESS;
    LOCK;
    cl_int error = finish_all();
    e->status = error ? error : CL_COMPLETE;
    UNLOCK;
    tell(e);
    return error;
}

cl_int clWaitForEvents(cl_uint count, const cl_event *events) {
    if (!count || !events) return CL_INVALID_VALUE;
    for (cl_uint i = 0; i < count; i++) NEED(events[i], IS_EVENT, CL_INVALID_EVENT);
    cl_int error = CL_SUCCESS;
    for (cl_uint i = 0; i < count; i++) {
        wait_for(events[i]);
        if (events[i]->status < 0) error = CL_EXEC_STATUS_ERROR_FOR_EVENTS_IN_WAIT_LIST;
    }
    return error;
}
cl_int clGetEventInfo(cl_event e, cl_event_info what, INFO) {
    NEED(e, IS_EVENT, CL_INVALID_EVENT);
    switch (what) {
    case CL_EVENT_COMMAND_QUEUE: GIVE(cl_command_queue, e->queue);
    case CL_EVENT_CONTEXT: GIVE(cl_context, e->context);
    case CL_EVENT_COMMAND_TYPE: GIVE(cl_command_type, e->type);
    case CL_EVENT_REFERENCE_COUNT: GIVE(cl_uint, e->o.refs);
    case CL_EVENT_COMMAND_EXECUTION_STATUS:
        /* A program that asks again and again must see an end. */
        if (e->type != CL_COMMAND_USER) wait_for(e);
        GIVE(cl_int, e->status);
    }
    return CL_INVALID_VALUE;
}
cl_event clCreateUserEvent(cl_context c, cl_int *error) {
    cl_event e = is(c, IS_CONTEXT) ? new_object(sizeof *e, IS_EVENT) : NULL;
    if (!e) { answer(error, is(c, IS_CONTEXT) ? CL_OUT_OF_HOST_MEMORY : CL_INVALID_CONTEXT); return NULL; }
    e->context = c;
    e->type = CL_COMMAND_USER;
    e->status = CL_SUBMITTED;
    hold(c);
    answer(error, CL_SUCCESS);
    return e;
}
cl_int clSetUserEventStatus(cl_event e, cl_int status) {
    NEED(e, IS_EVENT, CL_INVALID_EVENT);
    if (e->type != CL_COMMAND_USER) return CL_INVALID_EVENT;
    if (status > 0) return CL_INVALID_VALUE;
    if (e->status <= 0) return CL_INVALID_OPERATION;
    __atomic_store_n(&e->status, status, __ATOMIC_RELEASE);
    tell(e);
    return CL_SUCCESS;
}
cl_int clSetEventCallback(cl_event e, cl_int when, void (*call)(cl_event, cl_int, void *), void *user) {
    NEED(e, IS_EVENT, CL_INVALID_EVENT);
    if (!call || when < 0 || when > CL_SUBMITTED) return CL_INVALID_VALUE;
    Told *t = malloc(sizeof *t);
    if (!t) return CL_OUT_OF_HOST_MEMORY;
    LOCK;
    *t = (Told){ e->told, when, call, user };
    e->told = t;
    UNLOCK;
    if (e->type != CL_COMMAND_USER) wait_for(e);
    tell(e);
    return CL_SUCCESS;
}
cl_int clRetainEvent(cl_event e) { return retain(e, IS_EVENT, CL_INVALID_EVENT); }
cl_int clReleaseEvent(cl_event e) {
    NEED(e, IS_EVENT, CL_INVALID_EVENT);
    if (!let(e, 0)) return CL_SUCCESS;
    for (Told *t = e->told, *next; t; t = next) { next = t->next; free(t); }
    if (e->queue) { if (let(e->queue, 1)) free_queue(e->queue); }
    else let_context(e->context);
    free(e);
    return CL_SUCCESS;
}
cl_int clGetEventProfilingInfo(cl_event e, cl_profiling_info what, INFO) {
    NEED(e, IS_EVENT, CL_INVALID_EVENT);
    if (!e->profiled || e->type == CL_COMMAND_USER) return CL_PROFILING_INFO_NOT_AVAILABLE;
    if (what < CL_PROFILING_COMMAND_QUEUED || what > CL_PROFILING_COMMAND_END) return CL_INVALID_VALUE;
    GIVE(cl_ulong, e->times[what - CL_PROFILING_COMMAND_QUEUED]);
}

/* ---- Commands ---- */

#define WAITS cl_uint wait_count, const cl_event *wait_list, cl_event *event
#define BEGIN cl_int e_ = check_waits(q, wait_count, wait_list); if (e_) return e_; cl_ulong start_ = nanoseconds()
#define END(type, error) return ended(q, type, start_, error, event)

static cl_int lost_or(cl_int fine) { return fine ? CL_SUCCESS : all.host < 0 ? CL_DEVICE_NOT_AVAILABLE : CL_OUT_OF_RESOURCES; }

cl_int clFlush(cl_command_queue q) {
    NEED(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE);
    LOCK;
    cl_int e = all.host > 0 && all.waits ? lost_or(alive(host_cl_submit())) : CL_SUCCESS;
    UNLOCK;
    return e;
}
cl_int clFinish(cl_command_queue q) {
    NEED(q, IS_QUEUE, CL_INVALID_COMMAND_QUEUE);
    LOCK;
    cl_int e = finish_all();
    UNLOCK;
    return e;
}

static int outside(cl_mem m, size_t offset, size_t size) { return offset > m->size || size > m->size - offset; }

cl_int clEnqueueReadBuffer(cl_command_queue q, cl_mem m, cl_bool blocking, size_t offset, size_t size, void *to, WAITS) {
    (void)blocking;
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    if (!to || outside(m, offset, size)) return CL_INVALID_VALUE;
    LOCK;
    cl_int e = lost_or(get_bytes(m->at + (uint32_t)offset, to, size));
    if (!e) e = finish_all();
    UNLOCK;
    END(CL_COMMAND_READ_BUFFER, e);
}
cl_int clEnqueueWriteBuffer(cl_command_queue q, cl_mem m, cl_bool blocking, size_t offset, size_t size, const void *from, WAITS) {
    (void)blocking;
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    if (!from || outside(m, offset, size)) return CL_INVALID_VALUE;
    LOCK;
    cl_int e = lost_or(put_bytes(m->at + (uint32_t)offset, from, size));
    UNLOCK;
    END(CL_COMMAND_WRITE_BUFFER, e);
}

/* A box of bytes: where its first one is, and how far rows and slices are from each other. */
typedef struct { size_t first, row, slice; } Box;

static int box(Box *b, const size_t *origin, const size_t *region, size_t row, size_t slice, size_t most) {
    if (!origin || !region || !region[0] || !region[1] || !region[2]) return 0;
    if (!row) row = region[0];
    if (!slice) slice = row * region[1];
    if (row < region[0] || slice < row * region[1] || slice % row) return 0;
    *b = (Box){ origin[2] * slice + origin[1] * row + origin[0], row, slice };
    return !most || (b->first < most && (region[2] - 1) * slice + (region[1] - 1) * row + region[0] <= most - b->first);
}

/* `m` and `other` of the memory, or `host` of the program. */
static cl_int copy_box(cl_command_queue q, cl_command_type type, cl_mem m, Box a, cl_mem other, uint8_t *host, Box b, const size_t *region,
                       cl_ulong start_, cl_event *event) {
    int fine = 1;
    LOCK;
    for (size_t z = 0; z < region[2] && fine; z++) for (size_t y = 0; y < region[1] && fine; y++) {
        uint32_t at = m->at + (uint32_t)(a.first + z * a.slice + y * a.row);
        size_t to = b.first + z * b.slice + y * b.row;
        fine = type == CL_COMMAND_COPY_BUFFER_RECT ? copy_bytes(at, other->at + (uint32_t)to, region[0])
             : type == CL_COMMAND_READ_BUFFER_RECT ? get_bytes(at, host + to, region[0]) : put_bytes(at, host + to, region[0]);
    }
    UNLOCK;
    END(type, lost_or(fine));
}

cl_int clEnqueueReadBufferRect(cl_command_queue q, cl_mem m, cl_bool blocking, const size_t *origin, const size_t *host_origin, const size_t *region,
                               size_t row, size_t slice, size_t host_row, size_t host_slice, void *to, WAITS) {
    (void)blocking;
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    Box a, b;
    if (!to || !box(&a, origin, region, row, slice, m->size) || !box(&b, host_origin, region, host_row, host_slice, 0)) return CL_INVALID_VALUE;
    return copy_box(q, CL_COMMAND_READ_BUFFER_RECT, m, a, NULL, to, b, region, start_, event);
}
cl_int clEnqueueWriteBufferRect(cl_command_queue q, cl_mem m, cl_bool blocking, const size_t *origin, const size_t *host_origin, const size_t *region,
                                size_t row, size_t slice, size_t host_row, size_t host_slice, const void *from, WAITS) {
    (void)blocking;
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    Box a, b;
    if (!from || !box(&a, origin, region, row, slice, m->size) || !box(&b, host_origin, region, host_row, host_slice, 0)) return CL_INVALID_VALUE;
    return copy_box(q, CL_COMMAND_WRITE_BUFFER_RECT, m, a, NULL, (uint8_t *)(uintptr_t)from, b, region, start_, event);
}
cl_int clEnqueueCopyBufferRect(cl_command_queue q, cl_mem from, cl_mem to, const size_t *from_origin, const size_t *to_origin, const size_t *region,
                               size_t from_row, size_t from_slice, size_t to_row, size_t to_slice, WAITS) {
    BEGIN;
    NEED(from, IS_MEM, CL_INVALID_MEM_OBJECT);
    NEED(to, IS_MEM, CL_INVALID_MEM_OBJECT);
    Box a, b;
    if (!box(&a, from_origin, region, from_row, from_slice, from->size) || !box(&b, to_origin, region, to_row, to_slice, to->size)) return CL_INVALID_VALUE;
    return copy_box(q, CL_COMMAND_COPY_BUFFER_RECT, from, a, to, NULL, b, region, start_, event);
}
cl_int clEnqueueCopyBuffer(cl_command_queue q, cl_mem from, cl_mem to, size_t from_offset, size_t to_offset, size_t size, WAITS) {
    BEGIN;
    NEED(from, IS_MEM, CL_INVALID_MEM_OBJECT);
    NEED(to, IS_MEM, CL_INVALID_MEM_OBJECT);
    if (outside(from, from_offset, size) || outside(to, to_offset, size)) return CL_INVALID_VALUE;
    uint32_t a = from->at + (uint32_t)from_offset, b = to->at + (uint32_t)to_offset;
    if (a < b + size && b < a + size) return CL_MEM_COPY_OVERLAP;
    LOCK;
    cl_int e = lost_or(copy_bytes(a, b, size));
    UNLOCK;
    END(CL_COMMAND_COPY_BUFFER, e);
}
cl_int clEnqueueFillBuffer(cl_command_queue q, cl_mem m, const void *pattern, size_t each, size_t offset, size_t size, WAITS) {
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    if (!pattern || !each || each > 128 || (each & (each - 1)) || offset % each || size % each || outside(m, offset, size)) return CL_INVALID_VALUE;
    LOCK;
    cl_int e = lost_or(fill_bytes(m->at + (uint32_t)offset, size, pattern, each));
    UNLOCK;
    END(CL_COMMAND_FILL_BUFFER, e);
}

/* A mapped part is a copy, which clEnqueueUnmapMemObject writes back. */
void *clEnqueueMapBuffer(cl_command_queue q, cl_mem m, cl_bool blocking, cl_map_flags flags, size_t offset, size_t size, WAITS, cl_int *error) {
    (void)blocking;
    cl_int e = check_waits(q, wait_count, wait_list);
    if (!e && !is(m, IS_MEM)) e = CL_INVALID_MEM_OBJECT;
    if (!e && (!size || outside(m, offset, size) || flags > 7 || ((flags & CL_MAP_WRITE_INVALIDATE_REGION) && (flags & 3)))) e = CL_INVALID_VALUE;
    if (e) { answer(error, e); return NULL; }
    cl_ulong start = nanoseconds();
    Mapped *p = calloc(1, sizeof *p);
    void *at = m->host ? m->host + offset : NULL, *own = NULL;
    if (p && !at && size <= SIZE_MAX - ALIGN && (own = malloc(size + ALIGN)))
        at = (void *)(((uintptr_t)own + ALIGN - 1) & ~(uintptr_t)(ALIGN - 1));
    if (!p || !at) { free(p); answer(error, CL_MAP_FAILURE); return NULL; }
    *p = (Mapped){ NULL, at, offset, size, (flags & (CL_MAP_WRITE | CL_MAP_WRITE_INVALIDATE_REGION)) != 0, own };
    LOCK;
    if (!(flags & CL_MAP_WRITE_INVALIDATE_REGION)) e = lost_or(get_bytes(m->at + (uint32_t)offset, at, size));
    if (!e) e = finish_all();
    if (!e) { p->next = m->maps; m->maps = p; }
    UNLOCK;
    if (!e) e = ended(q, CL_COMMAND_MAP_BUFFER, start, e, event);
    else { free(own); free(p); at = NULL; }
    answer(error, e);
    return at;
}
cl_int clEnqueueUnmapMemObject(cl_command_queue q, cl_mem m, void *at, WAITS) {
    BEGIN;
    NEED(m, IS_MEM, CL_INVALID_MEM_OBJECT);
    LOCK;
    Mapped **p = &m->maps, *found;
    while (*p && (*p)->at != at) p = &(*p)->next;
    found = *p;
    if (found) *p = found->next;
    cl_int e = !found ? CL_INVALID_VALUE : found->writes ? lost_or(put_bytes(m->at + (uint32_t)found->offset, at, found->size)) : CL_SUCCESS;
    UNLOCK;
    if (found) { free(found->own); free(found); }
    END(CL_COMMAND_UNMAP_MEM_OBJECT, e);
}
cl_int clEnqueueMigrateMemObjects(cl_command_queue q, cl_uint count, const cl_mem *mems, cl_mem_migration_flags flags, WAITS) {
    BEGIN;
    (void)flags;
    if (!count || !mems) return CL_INVALID_VALUE;
    for (cl_uint i = 0; i < count; i++) NEED(mems[i], IS_MEM, CL_INVALID_MEM_OBJECT);
    END(CL_COMMAND_MIGRATE_MEM_OBJECTS, CL_SUCCESS);
}

/* The size of the groups if the program leaves it to us. */
static void choose(size_t *local, const size_t *global, cl_uint dimensions) {
    size_t most = dimensions == 1 ? 64 : dimensions == 2 ? 8 : 4;
    for (cl_uint d = 0; d < 3; d++) {
        local[d] = 1;
        if (d >= dimensions) continue;
        for (size_t n = most; n > 1; n--) if (global[d] % n == 0) { local[d] = n; break; }
    }
}

static cl_int launch(cl_command_queue q, cl_kernel k, cl_uint dimensions, const size_t *offset, const size_t *global_, const size_t *local_) {
    NEED(k, IS_KERNEL, CL_INVALID_KERNEL);
    (void)q;
    const ClKernel *code = k->code;
    if (dimensions < 1 || dimensions > 3) return CL_INVALID_WORK_DIMENSION;
    if (!global_) return CL_INVALID_GLOBAL_WORK_SIZE;
    size_t global[3] = { 1, 1, 1 }, local[3] = { 1, 1, 1 };
    ClJob job = { .local_size = 0 };
    uint64_t items = 1;
    for (cl_uint d = 0; d < dimensions; d++) {
        global[d] = global_[d];
        if (!global[d] || global[d] > INT32_MAX) return CL_INVALID_GLOBAL_WORK_SIZE;
        if (offset) { if (offset[d] > UINT32_MAX - global[d]) return CL_INVALID_GLOBAL_OFFSET; job.offset[d] = (uint32_t)offset[d]; }
        if (items > (1ull << 40) / global[d]) return CL_INVALID_GLOBAL_WORK_SIZE;
        items *= global[d];
    }
    if (local_) for (cl_uint d = 0; d < dimensions; d++) local[d] = local_[d];
    else if (code->fixed[0]) for (int d = 0; d < 3; d++) local[d] = code->fixed[d] ? (size_t)code->fixed[d] : 1;
    else choose(local, global, dimensions);
    for (int d = 0; d < 3; d++) {
        if (!local[d] || local[d] > MOST_GROUP) return CL_INVALID_WORK_ITEM_SIZE;
        if (global[d] % local[d] || (code->fixed[0] && local[d] != (size_t)(code->fixed[d] ? code->fixed[d] : 1))) return CL_INVALID_WORK_GROUP_SIZE;
        job.local[d] = (int)local[d];
        job.groups[d] = (int)(global[d] / local[d]);
    }
    if (local[0] * local[1] * local[2] > MOST_GROUP) return CL_INVALID_WORK_GROUP_SIZE;

    uint32_t few[256], *u = code->uniforms <= 256 ? few : malloc((size_t)code->uniforms * 4);
    if (!u) return CL_OUT_OF_HOST_MEMORY;
    for (int d = 0; d < 3; d++) {
        u[U_GLOBAL + d] = (uint32_t)global[d];
        u[U_LOCAL + d] = (uint32_t)local[d];
        u[U_GROUPS + d] = (uint32_t)job.groups[d];
        u[U_OFFSET + d] = job.offset[d];
    }
    u[U_DIMENSIONS] = dimensions;
    u[U_CONSTANTS] = k->program->data;
    size_t bytes = (size_t)code->local_size;
    cl_int error = CL_SUCCESS;
    for (int i = 0; i < code->arg_count && !error; i++) {
        const ClArg *a = &code->args[i];
        const Arg *from = &k->args[i];
        if (!from->set) { error = CL_INVALID_KERNEL_ARGS; break; }
        if (a->kind == ARG_LOCAL) {
            bytes = (bytes + 15) & ~(size_t)15;
            u[a->at] = (uint32_t)bytes;
            if (from->size > MOST_LOCAL_BYTES) error = CL_OUT_OF_RESOURCES;
            bytes += from->size;
        } else if (a->kind != ARG_VALUE) {
            u[a->at] = from->mem ? from->mem->at : 0;
        } else {
            for (int w = 0; w < a->words; w++) {
                const uint8_t *p = (const uint8_t *)from->value + a->from[w];
                uint32_t x;
                uint16_t h;
                switch (a->how[w] << 4) {
                case AS_S8: x = (uint32_t)(int32_t)(int8_t)*p; break;
                case AS_U8: x = *p; break;
                case AS_S16: memcpy(&h, p, 2); x = (uint32_t)(int32_t)(int16_t)h; break;
                case AS_U16: memcpy(&h, p, 2); x = h; break;
                default: memcpy(&x, p, 4);
                }
                u[a->at + w] = x;
            }
        }
    }
    if (bytes > MOST_LOCAL_BYTES) error = CL_OUT_OF_RESOURCES;
    if (!error) {
        job.uniforms = u;
        job.local_size = code->needs_local ? (uint32_t)(bytes + 15) & ~15u : 0;
        LOCK;
        if (all.host < 0) {
            error = CL_DEVICE_NOT_AVAILABLE;
        } else if (all.host) {
            all.waits = 1;
            if (!k->host) k->host = host_cl_kernel(k->program->code, code);
            if (!k->host) error = CL_OUT_OF_RESOURCES;
            else error = lost_or(alive(host_cl_run(k->host, &job, code->uniforms)));
        } else {
            if (!k->run) k->run = cl_run_make(k->program->code, code);
            job.code = k->run;
            /* A program without buffers has memory too. */
            if (!k->run || !make_room(FIRST)) error = CL_OUT_OF_HOST_MEMORY;
            else {
                job.memory = all.memory;
                job.size = all.size;
                int fault = cl_run(&job);
                error = fault < 0 ? CL_OUT_OF_HOST_MEMORY : faults_of((uint32_t)fault);
            }
        }
        UNLOCK;
    }
    if (u != few) free(u);
    return error;
}

cl_int clEnqueueNDRangeKernel(cl_command_queue q, cl_kernel k, cl_uint dimensions, const size_t *offset, const size_t *global, const size_t *local, WAITS) {
    BEGIN;
    cl_int e = launch(q, k, dimensions, offset, global, local);
    END(CL_COMMAND_NDRANGE_KERNEL, e);
}
cl_int clEnqueueTask(cl_command_queue q, cl_kernel k, WAITS) {
    BEGIN;
    size_t one = 1;
    cl_int e = launch(q, k, 1, NULL, &one, &one);
    END(CL_COMMAND_TASK, e);
}
cl_int clEnqueueNativeKernel(cl_command_queue q, void (*call)(void *), void *args, size_t size, cl_uint mems, const cl_mem *mem, const void **places, WAITS) {
    BEGIN;
    (void)mem; (void)places;
    if (!call || !args != !size) return CL_INVALID_VALUE;
    if (mems) return CL_INVALID_OPERATION;      /* buffers have no address for the program */
    void *copy = size ? malloc(size) : NULL;
    if (size && !copy) return CL_OUT_OF_HOST_MEMORY;
    if (size) memcpy(copy, args, size);
    LOCK;
    cl_int e = finish_all();
    UNLOCK;
    if (!e) call(copy);
    free(copy);
    END(CL_COMMAND_NATIVE_KERNEL, e);
}
cl_int clEnqueueMarkerWithWaitList(cl_command_queue q, WAITS) { BEGIN; END(CL_COMMAND_MARKER, CL_SUCCESS); }
cl_int clEnqueueBarrierWithWaitList(cl_command_queue q, WAITS) { BEGIN; END(CL_COMMAND_BARRIER, CL_SUCCESS); }
cl_int clEnqueueMarker(cl_command_queue q, cl_event *event) { return event ? clEnqueueMarkerWithWaitList(q, 0, NULL, event) : CL_INVALID_VALUE; }
cl_int clEnqueueBarrier(cl_command_queue q) { return clEnqueueBarrierWithWaitList(q, 0, NULL, NULL); }
cl_int clEnqueueWaitForEvents(cl_command_queue q, cl_uint count, const cl_event *events) { return count ? check_waits(q, count, events) : CL_INVALID_VALUE; }

/* For tests: forgets the device. Nothing that was made for it can be used after this. */
void delta_cl_reset(int processor) {
    LOCK;
    if (all.host == 1) host_cl_close();
    for (Part *p = all.parts, *next; p; p = next) { next = p->next; free(p); }
    free(all.block);
    memset(&all, 0, sizeof all);
    only_processor = processor;
    UNLOCK;
}

void *clGetExtensionFunctionAddress(const char *name) { (void)name; return NULL; }
void *clGetExtensionFunctionAddressForPlatform(cl_platform_id p, const char *name) { (void)p; (void)name; return NULL; }
