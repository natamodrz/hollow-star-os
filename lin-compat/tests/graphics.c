/* OpenCL and OpenGL ES for a program made for Linux, without a C library: linked with the objects of
 * `lin-compat/libs`. `./delta.sh smoke` runs it. */
typedef unsigned long word;

long clGetPlatformIDs(unsigned, void **, unsigned *);
long clGetDeviceIDs(void *, word, unsigned, void **, unsigned *);
void *clCreateContext(const void *, unsigned, void *const *, void *, void *, int *);
void *clCreateCommandQueueWithProperties(void *, void *, const word *, int *);
void *clCreateProgramWithSource(void *, unsigned, const char **, const word *, int *);
int clBuildProgram(void *, unsigned, void *const *, const char *, void (*)(void *, void *), void *);
void *clCreateKernel(void *, const char *, int *);
void *clCreateBuffer(void *, word, word, void *, int *);
int clSetKernelArg(void *, unsigned, word, const void *);
int clEnqueueNDRangeKernel(void *, void *, unsigned, const word *, const word *, const word *, unsigned,
                           const void *, void **);
int clEnqueueReadBuffer(void *, void *, unsigned, word, word, void *, unsigned, const void *, void **);
int clEnqueueCopyBufferRect(void *, void *, void *, const word *, const word *, const word *, word, word,
                            word, word, unsigned, const void *, void **);

void delta_gl2_set_framebuffer(unsigned *, int, int);
unsigned glCreateShader(unsigned);
void glShaderSource(unsigned, int, const char *const *, const int *);
void glCompileShader(unsigned);
unsigned glCreateProgram(void);
void glAttachShader(unsigned, unsigned);
void glLinkProgram(unsigned);
void glGetProgramiv(unsigned, unsigned, int *);
void glUseProgram(unsigned);
int glGetUniformLocation(unsigned, const char *);
void glUniform4f(int, float, float, float, float);
void glVertexAttribPointer(unsigned, int, unsigned, unsigned char, int, const void *);
void glEnableVertexAttribArray(unsigned);
void glClearColor(float, float, float, float);
void glClear(unsigned);
void glDrawArrays(unsigned, int, int);
void glReadPixels(int, int, int, int, unsigned, unsigned, void *);

static long call(long number, long a, long b, long c) {
    long value;
    __asm__ volatile("syscall"
                     : "=a"(value)
                     : "a"(number), "D"(a), "S"(b), "d"(c)
                     : "rcx", "r11", "memory");
    return value;
}

static void say(const char *text) {
    word length = 0;
    while (text[length]) length++;
    call(1, 1, (long)text, length);
}

static void check(int good, const char *what) {
    if (good) return;
    say("LINUX GRAPHICS FAILED: ");
    say(what);
    say("\n");
    call(231, 1, 0, 0);
    __builtin_unreachable();
}

static int built;
/* A function of the program that the library calls. */
static void when_built(void *program, void *user) {
    (void)program;
    *(int *)user = 5;
    call(39, 0, 0, 0);
}

static void compute(void) {
    static const char *source = "kernel void add(global int *a, int n) {"
                                "  a[get_global_id(0)] = a[get_global_id(0)] * 2 + n; }";
    enum { COUNT = 256 };
    static int numbers[COUNT], copy[COUNT];
    word count = COUNT, none = 0;
    word at[3] = {0, 0, 0}, to[3] = {4, 1, 0}, size[3] = {8, 2, 1};
    void *platform, *device;
    int error, add = 7;
    check(!clGetPlatformIDs(1, &platform, 0) && !clGetDeviceIDs(platform, ~0u, 1, &device, 0), "device");
    void *context = clCreateContext(0, 1, &device, 0, 0, &error);
    check(context && !error, "clCreateContext");
    void *queue = clCreateCommandQueueWithProperties(context, device, &none, &error);
    check(queue && !error, "queue");
    void *program = clCreateProgramWithSource(context, 1, &source, 0, &error);
    check(!clBuildProgram(program, 1, &device, "", when_built, &built), "clBuildProgram");
    check(built == 5, "a function that is called back");
    void *kernel = clCreateKernel(program, "add", &error);
    for (int i = 0; i < COUNT; i++) numbers[i] = i;
    void *buffer = clCreateBuffer(context, 1 | 32, sizeof numbers, numbers, &error);
    void *other = clCreateBuffer(context, 1 | 32, sizeof copy, copy, &error);
    check(!clSetKernelArg(kernel, 0, sizeof buffer, &buffer) && !clSetKernelArg(kernel, 1, 4, &add), "arguments");
    check(!clEnqueueNDRangeKernel(queue, kernel, 1, 0, &count, 0, 0, 0, 0), "clEnqueueNDRangeKernel");
    check(!clEnqueueReadBuffer(queue, buffer, 1, 0, sizeof numbers, numbers, 0, 0, 0), "clEnqueueReadBuffer");
    for (int i = 0; i < COUNT; i++) check(numbers[i] == i * 2 + 7, "numbers of the kernel");
    /* 13 arguments: seven of them on the stack. */
    check(!clEnqueueCopyBufferRect(queue, buffer, other, at, to, size, 64, 0, 128, 0, 0, 0, 0), "copy");
    check(!clEnqueueReadBuffer(queue, other, 1, 0, sizeof copy, copy, 0, 0, 0), "second read");
    check(copy[33] == 7 && copy[34] == 9 && copy[65] == 16 * 2 + 7 && !copy[35] && !copy[1], "part of a buffer");
}

static void draw(void) {
    static const char *vertex = "attribute vec2 p; void main() { gl_Position = vec4(p, 0.0, 1.0); }";
    static const char *pixel = "precision mediump float; uniform vec4 c; void main() { gl_FragColor = c; }";
    static const float corners[] = {-1, -1, 1, -1, -1, 1};
    static unsigned picture[64 * 64];
    unsigned char seen[4], shaders[2];
    int linked = 0;
    delta_gl2_set_framebuffer(picture, 64, 64);
    unsigned program = glCreateProgram();
    for (int i = 0; i < 2; i++) {
        shaders[i] = glCreateShader(i ? 0x8B30 : 0x8B31);
        glShaderSource(shaders[i], 1, i ? &pixel : &vertex, 0);
        glCompileShader(shaders[i]);
        glAttachShader(program, shaders[i]);
    }
    glLinkProgram(program);
    glGetProgramiv(program, 0x8B82, &linked);
    check(linked, "glLinkProgram");
    glUseProgram(program);
    glClearColor(0, 0, 1, 1);
    glClear(0x4000);
    glUniform4f(glGetUniformLocation(program, "c"), 1, 0.2f, 0, 1);
    glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners);
    glEnableVertexAttribArray(0);
    glDrawArrays(4, 0, 3);
    glReadPixels(5, 5, 1, 1, 0x1908, 0x1401, seen);
    check(seen[0] == 255 && seen[1] == 51 && !seen[2], "a pixel in the triangle");
    glReadPixels(60, 60, 1, 1, 0x1908, 0x1401, seen);
    check(!seen[0] && seen[2] == 255, "a pixel beside the triangle");
}

int delta_vulkan_open(void);

__attribute__((used)) static void start(void) {
    compute();
    draw();
    check(!delta_vulkan_open(), "no Vulkan without Hollow Star VM");
    say("LINUX GRAPHICS OK\n");
    call(231, 0, 0, 0);
}

__asm__(".global _start\n_start:\n    and $-16, %rsp\n    call start\n");
