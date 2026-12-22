/*
  Compute: shows and checks OpenCL 1.2 (libOpenCL) on Hollow Star OS, with a window of SDL 2.
  Copyright (C) 2026 Hollow Star OS authors. zlib license, like SDL (see ports/sdl2/README.md).

    Compute              a window: ray tracing, path tracing, particles and a chemical reaction. Left
                         and Right or a click change the picture, Esc ends.
    Compute --selftest   no window: the language and the functions of OpenCL on the processor; prints
                         "OPENCL OK" when everything is right.
    Compute --opencl N   the same, then (in a virtual machine) on the graphics processor of the other
                         computer, where all pictures are compared, then speeds, then the window for N
                         seconds, then "SDL OPENCL OK".
*/
#include <SDL.h>
#include <CL/opencl.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define SIDE 512

/* Of libOpenCL: forgets the device. The next one is the processor, or the best. */
extern void delta_cl_reset(int processor);

static cl_context context;
static cl_command_queue queue;
static cl_device_id device;
static char device_name[128];

static int check(int ok, const char *what)
{
    if (!ok) {
        printf("WRONG: %s\n", what);
    }
    return ok;
}

/* ---------- Helpers ---------- */

static int begin(int processor)
{
    cl_platform_id platform;
    cl_int error;
    delta_cl_reset(processor);
    if (clGetPlatformIDs(1, &platform, NULL) || clGetDeviceIDs(platform, CL_DEVICE_TYPE_GPU, 1, &device, NULL)) {
        return check(0, "device");
    }
    clGetDeviceInfo(device, CL_DEVICE_NAME, sizeof(device_name), device_name, NULL);
    context = clCreateContext(NULL, 1, &device, NULL, NULL, &error);
    queue = clCreateCommandQueue(context, device, 0, &error);
    printf("OpenCL: %s\n", device_name);
    return check(!error, "queue");
}

static void end(void)
{
    clReleaseCommandQueue(queue);
    clReleaseContext(context);
}

static cl_program program(const char *source, const char *options)
{
    cl_int error;
    cl_program p = clCreateProgramWithSource(context, 1, &source, NULL, &error);
    if (clBuildProgram(p, 1, &device, options, NULL, NULL)) {
        static char log[2000];
        clGetProgramBuildInfo(p, device, CL_PROGRAM_BUILD_LOG, sizeof(log), log, NULL);
        printf("%s\n", log);
        clReleaseProgram(p);
        return NULL;
    }
    return p;
}

static cl_mem buffer(size_t size, const void *data)
{
    return clCreateBuffer(context, data ? CL_MEM_READ_WRITE | CL_MEM_COPY_HOST_PTR : CL_MEM_READ_WRITE, size, (void *)(uintptr_t)data, NULL);
}

/* ---------- The language ---------- */

typedef struct { const char *name; unsigned sum; const char *source; int local; } Test;
#define TEST(name, sum, local, ...) { name, sum, #__VA_ARGS__, local },
static const Test tests[] = {
#include "compute_tests.inc"
};

static unsigned sum_of(const int *values, int count)
{
    unsigned sum = 2166136261u;
    int i;
    for (i = 0; i < count; i++) {
        unsigned x = (unsigned)values[i];
        if ((x & 0x7FFFFFFF) > 0x7F800000 && (x & 0x7FFFFF) == 0x400000) {
            x = 0x7FC00000; /* there are many of what is no number */
        } else if (x == 0x80000000) {
            x = 0;
        }
        sum = (sum ^ x) * 16777619u;
    }
    return sum;
}

static int run_tests(int prints)
{
    static int in[128], out[512];
    static float reals[128];
    unsigned r = 1;
    int i, fine = 0, count = (int)(sizeof(tests) / sizeof(tests[0]));
    for (i = 0; i < 128; i++) {
        r = r * 1103515245u + 12345u;
        in[i] = i % 3 == 0 ? (int)(r % 2000) - 1000 : i % 3 == 1 ? (int)(r * 7919u) : (int)(r % 9);
        r = r * 1103515245u + 12345u;
        reals[i] = i % 4 == 3 ? (float)((int)(r % 21) - 10) * 0.5f : ((float)(r % 100000) - 50000.f) * (i % 2 ? 0.01f : 0.0001f);
    }
    in[5] = -2147483647 - 1;
    in[9] = -1;
    for (i = 0; i < count; i++) {
        static char source[4096];
        size_t items = 64, local = (size_t)tests[i].local;
        cl_program p;
        cl_kernel k;
        cl_mem a, b, o;
        cl_int error;
        SDL_snprintf(source, sizeof(source),
            "#define I kernel void t(global const int *in, global const float *fin, global int *out) { int i = get_global_id(0);\n"
            "#define F I global float *fo = (global float *)out;\n%s\n", tests[i].source);
        p = program(source, "");
        if (!check(p != NULL, tests[i].name)) {
            continue;
        }
        memset(out, 0, sizeof(out));
        k = clCreateKernel(p, "t", &error);
        a = buffer(sizeof(in), in);
        b = buffer(sizeof(reals), reals);
        o = buffer(sizeof(out), out);
        clSetKernelArg(k, 0, sizeof(a), &a);
        clSetKernelArg(k, 1, sizeof(b), &b);
        clSetKernelArg(k, 2, sizeof(o), &o);
        error = clEnqueueNDRangeKernel(queue, k, 1, NULL, &items, local ? &local : NULL, 0, NULL, NULL);
        if (!error) {
            error = clEnqueueReadBuffer(queue, o, CL_TRUE, 0, sizeof(out), out, 0, NULL, NULL);
        }
        if (prints) {
            printf("%08x %s\n", sum_of(out, 512), tests[i].name);
        }
        if (check(!error && sum_of(out, 512) == tests[i].sum, tests[i].name)) {
            fine++;
        }
        clReleaseMemObject(a);
        clReleaseMemObject(b);
        clReleaseMemObject(o);
        clReleaseKernel(k);
        clReleaseProgram(p);
    }
    printf("Language: %d of %d\n", fine, count);
    return fine == count;
}

/* Those with results that are a little different everywhere. */
static int run_math(void)
{
    static const char *source =
        "kernel void t(global const float *x, global float *o) { int i = get_global_id(0); float a = x[i], p = fabs(a) + 0.01f; o += i * 12;"
        "o[0] = sin(a); o[1] = cos(a); o[2] = atan2(a, 2.0f); o[3] = exp(a * 0.2f); o[4] = log(p); o[5] = pow(p, 1.7f);"
        "o[6] = tanh(a * 0.1f); o[7] = cbrt(a); o[8] = tan(a * 0.01f); o[9] = asin(a / 101.0f); o[10] = length((float4)(a, 1, 2, 3)); o[11] = exp2(p * 0.1f); }";
    static float x[64], o[64 * 12];
    cl_program p = program(source, "");
    cl_kernel k = p ? clCreateKernel(p, "t", NULL) : NULL;
    cl_mem a = buffer(sizeof(x), NULL), b = buffer(sizeof(o), NULL);
    size_t items = 64;
    int i, n, fine = 1;
    if (!check(k != NULL, "functions")) {
        return 0;
    }
    for (i = 0; i < 64; i++) {
        x[i] = ((float)i - 31.7f) * 3.1f;
    }
    clEnqueueWriteBuffer(queue, a, CL_FALSE, 0, sizeof(x), x, 0, NULL, NULL);
    clSetKernelArg(k, 0, sizeof(a), &a);
    clSetKernelArg(k, 1, sizeof(b), &b);
    clEnqueueNDRangeKernel(queue, k, 1, NULL, &items, NULL, 0, NULL, NULL);
    clEnqueueReadBuffer(queue, b, CL_TRUE, 0, sizeof(o), o, 0, NULL, NULL);
    for (i = 0; i < 64; i++) {
        double v = x[i], q = fabs((float)v) + 0.01f;
        double want[12] = {
            sin(v), cos(v), atan2(v, 2), exp((float)(v * 0.2f)), log(q), pow(q, 1.7f), tanh(v * 0.1), v < 0 ? -pow(-v, 1 / 3.0) : pow(v, 1 / 3.0),
            tan(v * 0.01), asin(v / 101), sqrt(v * v + 14), exp2(q * 0.1)
        };
        for (n = 0; n < 12; n++) {
            double off = fabs(o[i * 12 + n] - want[n]), size = fabs(want[n]);
            if (off > 4e-6 * (size > 0.3 ? size : 0.3)) {
                printf("function %d of %d/1000: %d instead of %d (millionths)\n", n, (int)(v * 1000), (int)(o[i * 12 + n] * 1e6), (int)(want[n] * 1e6));
                fine = 0;
            }
        }
    }
    clReleaseKernel(k);
    clReleaseProgram(p);
    clReleaseMemObject(a);
    clReleaseMemObject(b);
    return check(fine, "functions");
}

/* ---------- The library ---------- */

static int calls;
static void CL_CALLBACK called(cl_event event, cl_int status, void *user)
{
    (void)event;
    calls += status == CL_COMPLETE && user == &calls;
}

static int run_library(void)
{
    static const char *source =
        "typedef struct { float3 p; int n; uchar c; long l; } S;"
        "kernel void add(global int *a, const int b, const S s, float2 f, char c, local int *l, constant int *t) {"
        " int i = get_global_id(0), j = get_local_id(0); l[j] = a[i]; barrier(CLK_LOCAL_MEM_FENCE);"
        " a[i] = l[get_local_size(0) - 1 - j] + b + s.n + (int)s.p.z + s.c + (int)s.l + (int)f.y + c + t[1]; }"
        "kernel __attribute__((reqd_work_group_size(4, 2, 1))) void where(global int *a) {"
        " a[get_global_id(1) * 8 + get_global_id(0) - 2] = get_group_id(0) * 100 + get_group_id(1) * 10 + get_local_id(0) + get_global_offset(0); }"
        "kernel void many(global uint *n, uint turns) { for (uint i = 0; i < turns; i++) atomic_inc(n); }"
        "kernel void outside(global int *a, int at) { a[at] = 7; a[0] = a[at + 1] + 1; }";
    struct { cl_float3 p; cl_int n; cl_uchar c; cl_long l; } s = { { { 1, 2, 3 } }, 10, 200, 1000 };
    int data[64], got[64], table[2] = { 5, 50000 }, i, b = 100000, fine = 1;
    cl_float2 f = { { 1, 7 } };
    cl_char c = -3;
    cl_int error = 0, status = 1;
    cl_uint n = 0, turns = 100;
    cl_event event;
    cl_ulong from = 0, to = 0;
    char text[64];
    size_t size, items = 64, local = 16, offset[2] = { 2, 0 }, two[2] = { 8, 8 };
    cl_program p = program(source, "-DUNUSED=1 -cl-mad-enable"), again;
    cl_kernel k[4];
    cl_mem m, t, part;
    int *map;
    cl_command_queue timed = clCreateCommandQueue(context, device, CL_QUEUE_PROFILING_ENABLE, &error);
    cl_buffer_region region = { 128, 64 };
    unsigned char *binary;
    const unsigned char *binary_;

    if (!check(p && !clCreateKernelsInProgram(p, 4, k, &n) && n == 4, "kernels")) {
        return 0;
    }
    for (i = 0; i < 64; i++) {
        data[i] = i;
    }
    m = buffer(sizeof(data), data);
    t = buffer(sizeof(table), table);
    fine &= check(clEnqueueNDRangeKernel(queue, k[0], 1, NULL, &items, &local, 0, NULL, NULL) == CL_INVALID_KERNEL_ARGS, "missing arguments");
    error = clSetKernelArg(k[0], 0, sizeof(m), &m) | clSetKernelArg(k[0], 1, sizeof(b), &b) | clSetKernelArg(k[0], 2, sizeof(s), &s)
          | clSetKernelArg(k[0], 3, sizeof(f), &f) | clSetKernelArg(k[0], 4, 1, &c) | clSetKernelArg(k[0], 5, 16 * 4, NULL) | clSetKernelArg(k[0], 6, sizeof(t), &t);
    fine &= check(!error, "arguments");
    fine &= check(clSetKernelArg(k[0], 1, 8, &b) == CL_INVALID_ARG_SIZE && clSetKernelArg(k[0], 9, 4, &b) == CL_INVALID_ARG_INDEX, "wrong arguments");
    fine &= check(!clEnqueueNDRangeKernel(timed, k[0], 1, NULL, &items, &local, 0, NULL, &event), "kernel");
    clSetEventCallback(event, CL_COMPLETE, called, &calls);
    fine &= check(!clWaitForEvents(1, &event) && calls == 1, "events");
    clGetEventInfo(event, CL_EVENT_COMMAND_EXECUTION_STATUS, sizeof(status), &status, NULL);
    clGetEventProfilingInfo(event, CL_PROFILING_COMMAND_START, sizeof(from), &from, NULL);
    clGetEventProfilingInfo(event, CL_PROFILING_COMMAND_END, sizeof(to), &to, NULL);
    fine &= check(status == CL_COMPLETE && to > from, "times");
    clReleaseEvent(event);
    clEnqueueReadBuffer(queue, m, CL_TRUE, 0, sizeof(got), got, 0, NULL, NULL);
    for (i = 0; i < 64; i++) {
        fine &= check(got[i] == i / 16 * 16 + 15 - i % 16 + 100000 + 10 + 3 + 200 + 1000 + 7 - 3 + 50000, "values and local memory");
    }

    /* Two dimensions, an offset and a fixed size of the groups. */
    clSetKernelArg(k[1], 0, sizeof(m), &m);
    fine &= check(clEnqueueNDRangeKernel(queue, k[1], 2, NULL, two, two, 0, NULL, NULL) == CL_INVALID_WORK_GROUP_SIZE, "fixed groups");
    fine &= check(!clEnqueueNDRangeKernel(queue, k[1], 2, offset, two, NULL, 0, NULL, NULL), "offset");
    map = clEnqueueMapBuffer(queue, m, CL_TRUE, CL_MAP_READ | CL_MAP_WRITE, 0, sizeof(data), 0, NULL, NULL, &error);
    if (check(map && !error, "mapping")) {
        for (i = 0; i < 64; i++) {
            fine &= check(map[i] == i % 8 / 4 * 100 + i / 16 * 10 + i % 4 + 2, "groups");
            map[i] = -i;
        }
        clEnqueueUnmapMemObject(queue, m, map, 0, NULL, NULL);
    } else {
        fine = 0;
    }

    /* Parts, copies and patterns. */
    part = clCreateSubBuffer(m, 0, CL_BUFFER_CREATE_TYPE_REGION, &region, &error);
    fine &= check(!error, "part of a buffer");
    clEnqueueFillBuffer(queue, part, table, 8, 8, 16, 0, NULL, NULL);
    clEnqueueCopyBuffer(queue, m, part, 4, 32, 12, 0, NULL, NULL);
    clEnqueueReadBuffer(queue, m, CL_TRUE, 128, 64, got, 0, NULL, NULL);
    fine &= check(got[1] == -33 && got[2] == 5 && got[3] == 50000 && got[5] == 50000 && got[6] == -38 && got[8] == -1 && got[10] == -3 && got[11] == -43, "copies");
    {
        size_t origin[3] = { 4, 1, 0 }, host[3] = { 0, 0, 0 }, box[3] = { 8, 3, 1 };
        clEnqueueReadBufferRect(queue, m, CL_TRUE, origin, host, box, 32, 0, 8, 0, got, 0, NULL, NULL);
        fine &= check(got[0] == -9 && got[1] == -10 && got[2] == -17 && got[5] == -26, "box");
    }

    /* Many items change one number. */
    b = 0;
    clEnqueueWriteBuffer(queue, m, CL_TRUE, 0, 4, &b, 0, NULL, NULL);
    clSetKernelArg(k[2], 0, sizeof(m), &m);
    clSetKernelArg(k[2], 1, 4, &turns);
    items = 5000;
    clEnqueueNDRangeKernel(queue, k[2], 1, NULL, &items, NULL, 0, NULL, NULL);
    clEnqueueReadBuffer(queue, m, CL_TRUE, 0, 4, &b, 0, NULL, NULL);
    fine &= check(b == 500000, "atomic numbers");

    /* A wrong address does nothing. */
    b = 0x20000000;
    items = 1;
    clSetKernelArg(k[3], 0, sizeof(m), &m);
    clSetKernelArg(k[3], 1, 4, &b);
    fine &= check(!clEnqueueNDRangeKernel(queue, k[3], 1, NULL, &items, NULL, 0, NULL, NULL), "wrong address");
    clEnqueueReadBuffer(queue, m, CL_TRUE, 0, 4, &b, 0, NULL, NULL);
    fine &= check(b == 1, "wrong address");

    /* Programs: binaries, errors, information. */
    clGetProgramInfo(p, CL_PROGRAM_BINARY_SIZES, sizeof(size), &size, NULL);
    binary = malloc(size);
    clGetProgramInfo(p, CL_PROGRAM_BINARIES, sizeof(binary), &binary, NULL);
    binary_ = binary;
    again = clCreateProgramWithBinary(context, 1, &device, &size, &binary_, &status, &error);
    fine &= check(again && !status && !clBuildProgram(again, 0, NULL, NULL, NULL, NULL), "binary");
    if (again) {
        clReleaseProgram(again);
    }
    free(binary);
    clGetKernelArgInfo(k[0], 2, CL_KERNEL_ARG_NAME, sizeof(text), text, NULL);
    clGetKernelInfo(k[0], CL_KERNEL_NUM_ARGS, sizeof(n), &n, NULL);
    fine &= check(!strcmp(text, "s") && n == 7, "names");
    {
        const char *wrong = "kernel void t(global int *a) {\n  a[0] = nothing;\n}\n";
        char log[256] = "";
        again = clCreateProgramWithSource(context, 1, &wrong, NULL, &error);
        error = clBuildProgram(again, 1, &device, "", NULL, NULL);
        clGetProgramBuildInfo(again, device, CL_PROGRAM_BUILD_LOG, sizeof(log), log, NULL);
        fine &= check(error == CL_BUILD_PROGRAM_FAILURE && strstr(log, ":2:") && strstr(log, "nothing"), "error message");
        clReleaseProgram(again);
    }
    for (i = 0; i < 4; i++) {
        clReleaseKernel(k[i]);
    }
    clReleaseProgram(p);
    clReleaseMemObject(part);
    clReleaseMemObject(m);
    clReleaseMemObject(t);
    clReleaseCommandQueue(timed);
    calls = 0;
    return fine;
}

/* ---------- Pictures ---------- */

#define KERNELS(...) #__VA_ARGS__
static const char *const scene_source = KERNELS(
    uint to_color(float3 c) {
        uint4 v = convert_uint4((float4)(clamp(c, 0.0f, 1.0f), 1.0f) * 255.0f + 0.5f);
        return v.w << 24 | v.x << 16 | v.y << 8 | v.z;
    }

    typedef struct { float4 place; float4 color; } Ball;
    constant Ball balls[5] = {
        { (float4)(0.0f, 1.0f, 0.0f, 1.0f), (float4)(0.95f, 0.75f, 0.2f, 0.35f) },
        { (float4)(-2.2f, 0.7f, 0.6f, 0.7f), (float4)(0.25f, 0.45f, 0.95f, 0.2f) },
        { (float4)(2.1f, 0.8f, 0.4f, 0.8f), (float4)(0.9f, 0.25f, 0.2f, 0.2f) },
        { (float4)(0.9f, 0.4f, -1.7f, 0.4f), (float4)(0.3f, 0.85f, 0.4f, 0.1f) },
        { (float4)(-1.0f, 0.45f, -1.6f, 0.45f), (float4)(0.9f, 0.9f, 0.95f, 0.75f) }
    };
    float hit(float3 from, float3 way, int *which, float time) {
        float best = 1e9f;
        *which = -1;
        for (int i = 0; i < 5; i++) {
            float3 p = balls[i].place.xyz;
            p.y += i ? 0.25f * fabs(sin(time * 2.0f + i)) : 0.0f;
            float3 d = p - from;
            float b = dot(d, way), c = dot(d, d) - balls[i].place.w * balls[i].place.w, h = b * b - c;
            if (h < 0.0f) continue;
            float t = b - sqrt(h);
            if (t > 0.001f && t < best) { best = t; *which = i; }
        }
        if (way.y < -0.0001f) {
            float t = -from.y / way.y;
            if (t > 0.001f && t < best) { best = t; *which = 5; }
        }
        return best;
    }
    kernel void rays(global uint *out, int side, float time) {
        int x = get_global_id(0);
        int y = get_global_id(1);
        float3 from = (float3)(5.0f * sin(time * 0.3f), 2.2f, -5.0f * cos(time * 0.3f));
        float3 ahead = normalize((float3)(0.0f, 0.7f, 0.0f) - from), right = normalize(cross((float3)(0.0f, 1.0f, 0.0f), ahead)), up = cross(ahead, right);
        float2 at = ((float2)(x, side - y) + 0.5f) / side * 2.0f - 1.0f;
        float3 way = normalize(ahead * 1.6f + right * at.x + up * at.y), sun = normalize((float3)(0.6f, 0.9f, -0.5f));
        float3 color = 0.0f;
        float part = 1.0f;
        for (int turn = 0; turn < 5; turn++) {
            int which;
            float t = hit(from, way, &which, time);
            if (which < 0) {
                float high = max(way.y, 0.0f);
                color += part * (mix((float3)(0.75f, 0.85f, 1.0f), (float3)(0.2f, 0.4f, 0.8f), sqrt(high)) + pow(max(dot(way, sun), 0.0f), 200.0f));
                break;
            }
            float3 p = from + way * t, n;
            float4 look;
            if (which == 5) {
                n = (float3)(0.0f, 1.0f, 0.0f);
                look = ((int)floor(p.x) + (int)floor(p.z)) & 1 ? (float4)(0.8f, 0.8f, 0.8f, 0.15f) : (float4)(0.2f, 0.22f, 0.26f, 0.15f);
            } else {
                float3 middle = balls[which].place.xyz;
                middle.y += which ? 0.25f * fabs(sin(time * 2.0f + which)) : 0.0f;
                n = normalize(p - middle);
                look = balls[which].color;
            }
            int other;
            float light = max(dot(n, sun), 0.0f);
            p += n * 0.001f;
            if (light > 0.0f) { hit(p, sun, &other, time); if (other >= 0) light = 0.0f; }
            color += part * (1.0f - look.w) * look.xyz * (0.25f + light);
            part *= look.w;
            if (part < 0.01f) break;
            from = p;
            way -= 2.0f * dot(way, n) * n;
        }
        out[y * side + x] = to_color(sqrt(color));
    }

    float next(uint *s) { *s ^= *s << 13; *s ^= *s >> 17; *s ^= *s << 5; return (*s >> 8) * (1.0f / 16777216.0f); }
    kernel void paths(global uint *out, global float4 *all, int side, int turn, int samples) {
        int x = get_global_id(0), y = get_global_id(1);
        uint seed = (uint)(y * side + x) * 1973u + (uint)turn * 9277u + 26699u;
        seed = (seed ^ (seed >> 16)) * 0x45d9f3bu | 1u;
        float3 sum = 0.0f;
        for (int s = 0; s < samples; s++) {
            float2 at = ((float2)(x + next(&seed), side - y - next(&seed))) / side * 2.0f - 1.0f;
            float3 from = (float3)(0.0f, 1.0f, -3.4f), way = normalize((float3)(at, 2.4f)), weight = 1.0f;
            for (int step = 0; step < 6; step++) {
                /* A room of 2 x 2 x 2 with two balls. */
                float3 low = (float3)(-1.0f, 0.0f, -4.0f), high = (float3)(1.0f, 2.0f, 1.0f);
                float3 safe = select(way, (float3)(1e-6f), fabs(way) < 1e-6f);
                float3 t = max((low - from) / safe, (high - from) / safe);
                float far = min(t.x, min(t.y, t.z));
                float3 n = far == t.x ? (float3)(-sign(way.x), 0, 0) : far == t.y ? (float3)(0, -sign(way.y), 0) : (float3)(0, 0, -sign(way.z));
                float3 look = far == t.x ? (way.x < 0.0f ? (float3)(0.8f, 0.2f, 0.15f) : (float3)(0.2f, 0.7f, 0.25f)) : (float3)(0.75f);
                int mirror = 0, lamp = 0;
                float3 p = from + way * far;
                if (far == t.y && way.y > 0.0f && fabs(p.x) < 0.45f && fabs(p.z) < 0.45f) lamp = 1;
                for (int b = 0; b < 2; b++) {
                    float3 d = (b ? (float3)(0.42f, 0.35f, -0.35f) : (float3)(-0.42f, 0.45f, 0.3f)) - from;
                    float size = b ? 0.35f : 0.45f, q = dot(d, way), h = q * q - dot(d, d) + size * size;
                    if (h <= 0.0f) continue;
                    float near = q - sqrt(h);
                    if (near > 0.001f && near < far) { far = near; p = from + way * far; n = normalize(way * far - d); mirror = !b; lamp = 0; look = (float3)(0.9f); }
                }
                if (lamp) { sum += weight * 11.0f; break; }
                weight *= look;
                from = p + n * 0.0005f;
                if (mirror) { way -= 2.0f * dot(way, n) * n; continue; }
                float a = next(&seed) * 6.2831853f, z = next(&seed) * 2.0f - 1.0f, r = sqrt(1.0f - z * z);
                way = normalize(n * 1.001f + (float3)(r * cos(a), r * sin(a), z));
            }
        }
        float4 before = turn ? all[y * side + x] : (float4)(0.0f);
        before += (float4)(sum, (float)samples);
        all[y * side + x] = before;
        float3 c = before.xyz / before.w;
        out[y * side + x] = to_color(sqrt(c / (1.0f + c)) * 1.15f);
    }

    kernel void place(global float4 *p, global float4 *v) {
        int i = get_global_id(0);
        uint seed = i * 2654435761u + 77u;
        for (int k = 0; k < 4; k++) next(&seed);
        float a = next(&seed) * 6.2831853f, r = 0.15f + 0.75f * sqrt(next(&seed)), h = (next(&seed) - 0.5f) * 0.1f;
        p[i] = (float4)(r * cos(a), h, r * sin(a), 1.0f);
        v[i] = (float4)(-sin(a), 0.0f, cos(a), 0.0f) * 0.62f * sqrt(r);
    }
    /* Each one pulls each other one. */
    kernel void pull(global const float4 *p, global float4 *v, int count, float time) {
        int i = get_global_id(0);
        float3 me = p[i].xyz, sum = 0.0f;
        for (int k = 0; k < count; k++) {
            float3 d = p[k].xyz - me;
            float r = dot(d, d) + 0.002f;
            sum += d * (native_rsqrt(r) / r);
        }
        v[i].xyz += sum * (time * 0.6f / count);
    }
    kernel void go(global float4 *p, global const float4 *v, float time) { int i = get_global_id(0); p[i].xyz += v[i].xyz * time; }
    kernel void fade(global uint *sum) { sum[get_global_id(0)] = 0; }
    kernel void draw(global const float4 *p, global const float4 *v, volatile global uint *sum, int side, float turn) {
        int i = get_global_id(0);
        float s = sin(turn), c = cos(turn);
        float3 q = p[i].xyz;
        q = (float3)(q.x * c - q.z * s, q.y, q.x * s + q.z * c);
        q.yz = (float2)(q.y * 0.8f + q.z * 0.6f, q.z * 0.8f - q.y * 0.6f);
        float2 at = (q.xy / (2.2f + q.z) * 1.9f * 0.5f + 0.5f) * side;
        int2 k = convert_int2_rtn(at);
        if (any(k < 1) || any(k >= side - 2) || q.z < -2.0f) return;
        uint fast = (uint)clamp(length(v[i].xyz) * 40.0f, 0.0f, 60.0f);
        for (int y = 0; y < 2; y++) for (int x = 0; x < 2; x++) atomic_add(&sum[(k.y + y) * side + k.x + x], 65536u * (4u + fast / 4u) + (68u - fast));
    }
    kernel void show(global const uint *sum, global uint *out) {
        int i = get_global_id(0);
        float hot = (sum[i] >> 16) / 24.0f, cold = (sum[i] & 65535u) / 90.0f;
        out[i] = to_color((float3)(0.02f, 0.03f, 0.06f) + (float3)(1.0f, 0.75f, 0.35f) * (hot / (1.0f + hot)) + (float3)(0.15f, 0.35f, 0.9f) * (cold / (1.0f + cold)));
    }

    kernel void seeds(global float2 *a, int side) {
        int x = get_global_id(0), y = get_global_id(1);
        int in = (abs((x & 127) - 64) < 6) && (abs((y & 127) - 50 - (x >> 5)) < 6);
        a[y * side + x] = in ? (float2)(0.5f, 0.25f) : (float2)(1.0f, 0.0f);
    }
    float2 cell(global const float2 *a, int side, int x, int y) { return a[(y & (side - 1)) * side + (x & (side - 1))]; }
    kernel void react(global const float2 *a, global float2 *b, int side) {
        int x = get_global_id(0), y = get_global_id(1);
        float2 c = cell(a, side, x, y);
        float2 l = 0.2f * (cell(a, side, x - 1, y) + cell(a, side, x + 1, y) + cell(a, side, x, y - 1) + cell(a, side, x, y + 1))
                 + 0.05f * (cell(a, side, x - 1, y - 1) + cell(a, side, x + 1, y - 1) + cell(a, side, x - 1, y + 1) + cell(a, side, x + 1, y + 1)) - c;
        float r = c.x * c.y * c.y, feed = 0.037f, kill = 0.06f;
        b[y * side + x] = c + (float2)(l.x - r + feed * (1.0f - c.x), 0.5f * l.y + r - (feed + kill) * c.y);
    }
    kernel void dye(global const float2 *a, global uint *out, int side) {
        int x = get_global_id(0), y = get_global_id(1);
        float v = cell(a, side, x, y).y, dx = cell(a, side, x + 1, y).y - cell(a, side, x - 1, y).y, dy = cell(a, side, x, y + 1).y - cell(a, side, x, y - 1).y;
        float light = clamp(0.7f - (dx + dy) * 3.0f, 0.0f, 1.6f);
        out[y * side + x] = to_color(mix((float3)(0.05f, 0.08f, 0.16f), (float3)(1.0f, 0.75f, 0.25f), smoothstep(0.05f, 0.32f, v)) * light);
    }
);

enum { RAYS, PATHS, PARTICLES, REACTION, SCENES };
static const char *const names[SCENES] = { "Ray tracing", "Path tracing", "Particles", "Reaction" };
enum { K_RAYS, K_PATHS, K_PLACE, K_PULL, K_GO, K_FADE, K_DRAW, K_SHOW, K_SEEDS, K_REACT, K_DYE, KERNEL_COUNT };
static const char *const kernel_names[KERNEL_COUNT] = { "rays", "paths", "place", "pull", "go", "fade", "draw", "show", "seeds", "react", "dye" };

static struct {
    cl_program program;
    cl_kernel kernel[KERNEL_COUNT];
    cl_mem out, all, p, v, sum, a[2];
    int turn, particles, samples, steps;
} scene;

static void arg(int kernel, int index, size_t size, const void *value)
{
    clSetKernelArg(scene.kernel[kernel], (cl_uint)index, size, value);
}

static int run(int kernel, int dimensions, size_t w, size_t h)
{
    size_t size[2] = { w, h };
    cl_int error = clEnqueueNDRangeKernel(queue, scene.kernel[kernel], (cl_uint)dimensions, NULL, size, NULL, 0, NULL, NULL);
    if (error) {
        printf("%s: error %d\n", kernel_names[kernel], error);
    }
    return !error;
}

static int open_scenes(int particles, int samples, int steps)
{
    int i, side = SIDE, k;
    scene.program = program(scene_source, "-cl-fast-relaxed-math");
    if (!check(scene.program != NULL, "program of the pictures")) {
        return 0;
    }
    for (i = 0; i < KERNEL_COUNT; i++) {
        scene.kernel[i] = clCreateKernel(scene.program, kernel_names[i], NULL);
    }
    scene.particles = particles;
    scene.samples = samples;
    scene.steps = steps;
    scene.out = buffer(SIDE * SIDE * 4, NULL);
    scene.all = buffer(SIDE * SIDE * 16, NULL);
    scene.sum = buffer(SIDE * SIDE * 4, NULL);
    scene.p = buffer((size_t)particles * 16, NULL);
    scene.v = buffer((size_t)particles * 16, NULL);
    scene.a[0] = buffer(SIDE * SIDE * 8, NULL);
    scene.a[1] = buffer(SIDE * SIDE * 8, NULL);
    arg(K_RAYS, 0, sizeof(cl_mem), &scene.out);
    arg(K_RAYS, 1, 4, &side);
    arg(K_PATHS, 0, sizeof(cl_mem), &scene.out);
    arg(K_PATHS, 1, sizeof(cl_mem), &scene.all);
    arg(K_PATHS, 2, 4, &side);
    arg(K_PATHS, 4, 4, &scene.samples);
    for (k = K_PLACE; k <= K_GO; k++) {
        arg(k, 0, sizeof(cl_mem), &scene.p);
        arg(k, 1, sizeof(cl_mem), &scene.v);
    }
    arg(K_PULL, 2, 4, &scene.particles);
    arg(K_FADE, 0, sizeof(cl_mem), &scene.sum);
    arg(K_DRAW, 0, sizeof(cl_mem), &scene.p);
    arg(K_DRAW, 1, sizeof(cl_mem), &scene.v);
    arg(K_DRAW, 2, sizeof(cl_mem), &scene.sum);
    arg(K_DRAW, 3, 4, &side);
    arg(K_SHOW, 0, sizeof(cl_mem), &scene.sum);
    arg(K_SHOW, 1, sizeof(cl_mem), &scene.out);
    arg(K_SEEDS, 1, 4, &side);
    arg(K_REACT, 2, 4, &side);
    arg(K_DYE, 1, sizeof(cl_mem), &scene.out);
    arg(K_DYE, 2, 4, &side);
    scene.turn = 0;
    return check(scene.out && scene.all && scene.p && scene.v && scene.a[1], "memory of the pictures");
}

static void close_scenes(void)
{
    int i;
    for (i = 0; i < KERNEL_COUNT; i++) {
        clReleaseKernel(scene.kernel[i]);
    }
    clReleaseProgram(scene.program);
    clReleaseMemObject(scene.out);
    clReleaseMemObject(scene.all);
    clReleaseMemObject(scene.sum);
    clReleaseMemObject(scene.p);
    clReleaseMemObject(scene.v);
    clReleaseMemObject(scene.a[0]);
    clReleaseMemObject(scene.a[1]);
}

/* One more picture. `scene.turn` is 0 for the first. */
static int picture(int which, float time, void *pixels, size_t pitch)
{
    int fine = 1, i;
    const float step = 0.02f;
    if (which == RAYS) {
        arg(K_RAYS, 2, 4, &time);
        fine = run(K_RAYS, 2, SIDE, SIDE);
    } else if (which == PATHS) {
        arg(K_PATHS, 3, 4, &scene.turn);
        fine = run(K_PATHS, 2, SIDE, SIDE);
    } else if (which == PARTICLES) {
        size_t n = (size_t)scene.particles;
        float turn = 0.3f + scene.turn * 0.004f;
        if (!scene.turn) {
            fine = run(K_PLACE, 1, n, 1);
        }
        arg(K_PULL, 3, 4, &step);
        arg(K_GO, 2, 4, &step);
        arg(K_DRAW, 4, 4, &turn);
        fine = fine && run(K_PULL, 1, n, 1) && run(K_GO, 1, n, 1) && run(K_FADE, 1, SIDE * SIDE, 1) && run(K_DRAW, 1, n, 1) && run(K_SHOW, 1, SIDE * SIDE, 1);
    } else {
        if (!scene.turn) {
            arg(K_SEEDS, 0, sizeof(cl_mem), &scene.a[0]);
            fine = run(K_SEEDS, 2, SIDE, SIDE);
        }
        for (i = 0; i < scene.steps && fine; i++) {
            arg(K_REACT, 0, sizeof(cl_mem), &scene.a[i & 1]);
            arg(K_REACT, 1, sizeof(cl_mem), &scene.a[!(i & 1)]);
            fine = run(K_REACT, 2, SIDE, SIDE);
        }
        arg(K_DYE, 0, sizeof(cl_mem), &scene.a[0]);
        fine = fine && run(K_DYE, 2, SIDE, SIDE);
    }
    scene.turn++;
    if (fine && pitch == SIDE * 4) {
        fine = !clEnqueueReadBuffer(queue, scene.out, CL_TRUE, 0, SIDE * SIDE * 4, pixels, 0, NULL, NULL);
    } else if (fine) {
        size_t zero[3] = { 0, 0, 0 }, box[3] = { SIDE * 4, SIDE, 1 };
        fine = !clEnqueueReadBufferRect(queue, scene.out, CL_TRUE, zero, zero, box, SIDE * 4, 0, pitch, 0, pixels, 0, NULL, NULL);
    }
    return fine;
}

static int make_pictures(Uint32 *pictures, const char *folder)
{
    int which, i, fine = open_scenes(1024, 1, 8);
    for (which = 0; which < SCENES && fine; which++) {
        Uint32 *to = pictures + which * SIDE * SIDE;
        scene.turn = 0;
        for (i = 0; i < 2 && fine; i++) {
            fine = picture(which, 1.0f, to, SIDE * 4);
        }
        if (folder && fine) {
            char path[256];
            FILE *file;
            SDL_snprintf(path, sizeof(path), "%s/%d.ppm", folder, which);
            file = fopen(path, "wb");
            if (file) {
                fprintf(file, "P6 %d %d 255\n", SIDE, SIDE);
                for (i = 0; i < SIDE * SIDE; i++) {
                    Uint8 c[3] = { (Uint8)(to[i] >> 16), (Uint8)(to[i] >> 8), (Uint8)to[i] };
                    fwrite(c, 1, 3, file);
                }
                fclose(file);
            }
        }
    }
    close_scenes();
    return check(fine, "pictures");
}

/* Parts of 1000 that differ by more than 8 of 255. */
static int compare(const Uint32 *a, const Uint32 *b)
{
    int which, i, k, fine = 1;
    for (which = 0; which < SCENES; which++) {
        int differ = 0;
        for (i = 0; i < SIDE * SIDE; i++, a++, b++) {
            for (k = 0; k < 24; k += 8) {
                if (abs((int)(*a >> k & 255) - (int)(*b >> k & 255)) > 8) {
                    differ++;
                    break;
                }
            }
        }
        differ = differ * 1000 / (SIDE * SIDE);
        printf("%s: %d of 1000 differ\n", names[which], differ);
        /* A path that turns only a little elsewhere ends in another place. */
        fine &= check(differ <= (which == PATHS ? 60 : 10), names[which]);
    }
    return fine;
}

static int measure(int processor)
{
    static Uint32 pixels[SIDE * SIDE];
    int which, fine = open_scenes(processor ? 1024 : 16384, 1, processor ? 4 : 16);
    for (which = 0; which < SCENES && fine; which++) {
        Uint32 start, time;
        int count = 0;
        scene.turn = 0;
        fine = picture(which, 0, pixels, SIDE * 4);
        start = SDL_GetTicks();
        do {
            fine = fine && picture(which, count * 0.02f, pixels, SIDE * 4);
            count++;
            time = SDL_GetTicks() - start;
        } while (time < 1500 && fine);
        printf("%s: %d.%d pictures/s\n", names[which], (int)(count * 1000 / time), (int)(count * 10000 / time % 10));
    }
    close_scenes();
    return fine;
}

/* ---------- The window ---------- */

static int window(int seconds)
{
    SDL_Window *w;
    SDL_Renderer *r;
    SDL_Texture *t;
    SDL_Event e;
    int which = 0, open = 1, count = 0, shown = -1, fine = 1, processor;
    Uint32 start, last, now;
    char title[200];
    cl_device_type type = 0;

    if (SDL_Init(SDL_INIT_VIDEO)) {
        return check(0, SDL_GetError());
    }
    clGetDeviceInfo(device, CL_DEVICE_TYPE, sizeof(type), &type, NULL);
    processor = type == CL_DEVICE_TYPE_CPU;
    w = SDL_CreateWindow("Compute", SDL_WINDOWPOS_UNDEFINED, SDL_WINDOWPOS_UNDEFINED, SIDE, SIDE, 0);
    r = w ? SDL_CreateRenderer(w, -1, SDL_RENDERER_SOFTWARE) : NULL;
    t = r ? SDL_CreateTexture(r, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_STREAMING, SIDE, SIDE) : NULL;
    if (!check(t != NULL, "window") || !open_scenes(processor ? 1024 : 16384, processor ? 1 : 2, processor ? 4 : 16)) {
        return 0;
    }
    start = last = SDL_GetTicks();
    while (open && fine) {
        void *pixels;
        int pitch;
        while (SDL_PollEvent(&e)) {
            int step = 0;
            if (e.type == SDL_QUIT) {
                open = 0;
            } else if (e.type == SDL_KEYDOWN) {
                step = e.key.keysym.sym == SDLK_RIGHT || e.key.keysym.sym == SDLK_SPACE ? 1 : e.key.keysym.sym == SDLK_LEFT ? SCENES - 1 : 0;
                if (e.key.keysym.sym == SDLK_ESCAPE) {
                    open = 0;
                }
            } else if (e.type == SDL_MOUSEBUTTONDOWN) {
                step = 1;
            }
            if (step) {
                which = (which + step) % SCENES;
                scene.turn = 0;
            }
        }
        now = SDL_GetTicks();
        if (seconds && now - start > (Uint32)seconds * 1000) {
            break;
        }
        if (seconds && (int)((now - start) * SCENES / (seconds * 1000)) != which) {
            which = (int)((now - start) * SCENES / (seconds * 1000)) % SCENES;
            scene.turn = 0;
        }
        if (which != shown || now - last > 1000) {
            if (which == shown) {
                int rate = (int)(count * 1000 / (now - last));
                SDL_snprintf(title, sizeof(title), "%s - %d fps - %s", names[which], rate, device_name);
                if (seconds) {
                    printf("Window, %s: %d pictures/s\n", names[which], rate);
                }
            } else {
                SDL_snprintf(title, sizeof(title), "%s - %s", names[which], device_name);
            }
            SDL_SetWindowTitle(w, title);
            shown = which;
            count = 0;
            last = now;
        }
        if (!SDL_LockTexture(t, NULL, &pixels, &pitch)) {
            fine = check(picture(which, (now - start) * 0.001f, pixels, (size_t)pitch), "picture");
            SDL_UnlockTexture(t);
        }
        SDL_RenderCopy(r, t, NULL, NULL);
        SDL_RenderPresent(r);
        count++;
    }
    close_scenes();
    SDL_DestroyTexture(t);
    SDL_DestroyRenderer(r);
    SDL_DestroyWindow(w);
    SDL_Quit();
    return fine;
}

static int on_processor(void)
{
    cl_device_type type = 0;
    clGetDeviceInfo(device, CL_DEVICE_TYPE, sizeof(type), &type, NULL);
    return type == CL_DEVICE_TYPE_CPU;
}

int main(int argc, char **argv)
{
    const char *what = argc > 1 ? argv[1] : "";
    int number = argc > 2 ? atoi(argv[2]) : 0, fine;
    if (!strcmp(what, "--selftest") || !strcmp(what, "--sums")) {
        fine = begin(1) && run_tests(what[3] == 'u') & run_math() & run_library();
        printf(fine ? "OPENCL OK\n" : "OPENCL FAILED\n");
        end();
        return !fine;
    }
    if (!strcmp(what, "--opencl")) {
        Uint32 *a = malloc(SCENES * SIDE * SIDE * 4), *b = malloc(SCENES * SIDE * SIDE * 4);
        const char *folder = getenv("COMPUTE_PICTURES");
        fine = a && b && begin(1) && run_tests(0) & run_math() & run_library() && make_pictures(a, folder);
        fine = fine && measure(1);
        end();
        fine = fine && begin(0);
        if (fine && !on_processor()) {
            fine = run_tests(0) & run_math() & run_library() && make_pictures(b, NULL) && compare(a, b) && measure(0);
        }
        fine = fine && (!number || window(number));
        printf(fine ? "SDL OPENCL OK\n" : "SDL OPENCL FAILED\n");
        end();
        return !fine;
    }
    fine = begin(0) && window(0);
    end();
    return !fine;
}
