/* linux <program> [arguments]: loads a program made for Linux and starts it. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <unistd.h>

extern char **environ;

char program_path[PATH_LENGTH];

#ifdef __x86_64__

/* Programs that can lie anywhere, the area of `mmap` is for the dynamic linker. */
#define ANYWHERE 0x01000000ul
#define STACK_SIZE (8ul << 20)

struct loaded {
    uintptr_t entry, base, segments, end;
    size_t segment_count;
    char interpreter[PATH_LENGTH];
};

long delta_call(long number, long a, long b, long c, long d) {
    long value;
    register long r10 __asm__("r10") = d;
    __asm__ volatile("int $0x80"
                     : "=a"(value)
                     : "a"(number), "D"(a), "S"(b), "d"(c), "r"(r10)
                     : "memory", "rcx", "r11", "cc");
    return value;
}

/* The kernel starts this instead of a system call of Linux, on the stack from `use_own_stack`, with
 * the saved registers there and in rdi. 105 = SignalReturn. Linux keeps the vector
 * registers, and C code uses them. */
__asm__(".global linux_entry\n"
        "linux_entry:\n"
        "    mov %rdi, %rbx\n"
        "    sub $512, %rsp\n"
        "    fxsave (%rsp)\n"
        "    call linux_call\n"
        "    fxrstor (%rsp)\n"
        "    mov %rbx, %rdi\n"
        "    mov $105, %eax\n"
        "    int $0x80\n"
        "    ud2\n");

static int read_header(int fd, struct elf *header) {
    if (pread(fd, header, sizeof *header, 0) != sizeof *header) return -ENOEXEC;
    if (memcmp(header->magic, "\177ELF\2\1", 6) || header->machine != MACHINE_X86_64 ||
        (header->type != TYPE_FIXED && header->type != TYPE_ANYWHERE) ||
        header->segment_size != sizeof(struct segment) || header->segment_count > MAX_SEGMENTS)
        return -ENOEXEC;
    return 0;
}

static long read_all(int fd, uintptr_t to, size_t length, long offset) {
    while (length) {
        ssize_t n = pread(fd, (void *)to, length, offset);
        if (n <= 0) return -EIO;
        to += n, offset += n, length -= n;
    }
    return 0;
}

/* `at` = where a program goes that can lie anywhere, 0 = let the kernel choose. */
static long load(const char *path, uintptr_t at, struct loaded *out) {
    struct elf header;
    struct segment list[MAX_SEGMENTS];
    uintptr_t start = ~0ul, end = 0;
    memset(out, 0, sizeof *out);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return result(-1);
    long error = read_header(fd, &header);
    size_t size = header.segment_count * sizeof *list;
    if (!error) error = read_all(fd, (uintptr_t)list, size, header.segments);
    for (int i = 0; !error && i < header.segment_count; i++) {
        struct segment *s = &list[i];
        if (s->type == INTERPRETER) {
            if (s->file_size >= PATH_LENGTH) error = -ENOEXEC;
            else error = read_all(fd, (uintptr_t)out->interpreter, s->file_size, s->offset);
        }
        if (s->type != LOAD || !s->memory_size) continue;
        uintptr_t last = s->address + s->memory_size;
        if (last < s->address || last > USER_END || s->file_size > s->memory_size) error = -ENOEXEC;
        if (s->address < start) start = s->address & ~(PAGE - 1);
        if (last > end) end = last;
    }
    if (!error && start >= end) error = -ENOEXEC;
    if (error) goto done;
    size_t pages = PAGE_UP(end - start) / PAGE;
    if (header.type == TYPE_FIXED) at = start;
    if (at) {
        error = delta_call(FOREIGN, FOREIGN_MAP, at, pages, 0);
    } else {
        long place = delta_call(VM_ALLOCATE, pages, 0, 0, 0);
        if (place < 0) error = place;
        at = place;
    }
    if (error) goto done;
    out->base = at - start;
    out->entry = out->base + header.entry;
    out->end = out->base + end;
    out->segment_count = header.segment_count;
    for (int i = 0; i < header.segment_count; i++) {
        struct segment *s = &list[i];
        if (s->type != LOAD || !s->memory_size) continue;
        uintptr_t to = out->base + s->address;
        if ((error = read_all(fd, to, s->file_size, s->offset))) goto done;
        if (header.segments >= s->offset && header.segments < s->offset + s->file_size)
            out->segments = to + header.segments - s->offset;
    }
    for (int i = 0; i < header.segment_count; i++) {
        struct segment *s = &list[i];
        if (s->type != LOAD || !s->memory_size || (s->flags & WRITE)) continue;
        uintptr_t to = (out->base + s->address) & ~(PAGE - 1);
        size_t length = out->base + s->address + s->memory_size - to;
        error = linux_mprotect(to, length, s->flags & EXECUTE ? 1 | 4 : 1);
        if (error) goto done;
    }
done:
    close(fd);
    return error;
}

static uintptr_t push_text(uintptr_t *top, const char *text) {
    size_t length = strlen(text) + 1;
    *top -= length;
    memcpy((void *)*top, text, length);
    return *top;
}

/* Fills the stack as the System V ABI describes it: arguments, variables, notes for the C library.
 * Returns the stack pointer. */
static uintptr_t fill_stack(uintptr_t top, int count, char **arguments, const struct loaded *program,
                            uintptr_t linker) {
    /* Notes of our C library for its own programs. */
    unsetenv("DELTA_FDS");
    unsetenv("DELTA_EMPTY");
    size_t variables = 0;
    while (environ[variables]) variables++;
    size_t words = 1 + count + 1 + variables + 1 + 2 * 17 + 2;
    uintptr_t platform = push_text(&top, "x86_64");
    uintptr_t name = push_text(&top, program_path);
    top = (top - 16) & ~15ul;
    uintptr_t random = top;
    getrandom((void *)random, 16, 0);
    uintptr_t text = top;
    for (int i = 0; i < count; i++) text -= strlen(arguments[i]) + 1;
    for (size_t i = 0; i < variables; i++) text -= strlen(environ[i]) + 1;
    uintptr_t *stack = (uintptr_t *)((text - words * sizeof(uintptr_t)) & ~15ul), *next = stack;
    *next++ = count;
    for (int i = 0; i < count; i++) *next++ = push_text(&top, arguments[i]);
    *next++ = 0;
    for (size_t i = 0; i < variables; i++) *next++ = push_text(&top, environ[i]);
    *next++ = 0;
    uint32_t features = 0, ignored;
    __asm__("cpuid" : "=d"(features), "=a"(ignored) : "a"(1) : "ebx", "ecx");
    uintptr_t notes[][2] = {
        {3, program->segments},      {4, sizeof(struct segment)},
        {5, program->segment_count}, {6, PAGE},
        {7, linker},                 {8, 0},
        {9, program->entry},         {11, getuid()},
        {12, geteuid()},             {13, getgid()},
        {14, getegid()},             {15, platform},
        {16, features},              {23, 0},
        {25, random},                {31, name},
        /* A C library ignores 0. */
        {33, make_vdso()},
    };
    _Static_assert(sizeof notes / sizeof *notes == 17, "`words` counts them");
    memcpy(next, notes, sizeof notes);
    next += 2 * (sizeof notes / sizeof *notes);
    next[0] = next[1] = 0;
    return (uintptr_t)stack;
}

int is_linux_program(const char *path) {
    struct elf header;
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    int found = !read_header(fd, &header);
    /* Ours have neither. */
    struct segment list[MAX_SEGMENTS];
    size_t size = found ? header.segment_count * sizeof *list : 0;
    found = found && !read_all(fd, (uintptr_t)list, size, header.segments);
    /* A static program may have no mark, but with the files of Linux there are none of ours. */
    size_t root = strlen(linux_root);
    int marked = !strncmp(path, linux_root, root) && path[root] == '/';
    enum { NOTE = 4 };
    for (int i = 0; found && i < header.segment_count; i++)
        marked |= list[i].type == INTERPRETER || list[i].type == NOTE;
    close(fd);
    return found && marked;
}

/* Another program in the same process. One for Linux needs this one again. */
static long replace(const char *path, char **arguments, char **variables) {
    char real[PATH_LENGTH], line[PATH_LENGTH] = {0};
    long kind = find_file(AT_FDCWD, path, 1, real);
    if (kind < 0) return kind;
    if (kind == MISSING) return -ENOENT;
    if (kind == FOLDER) return -EACCES;
    save_mappings();
    if (!is_linux_program(real)) {
        int fd = open(real, O_RDONLY | O_CLOEXEC);
        if (fd < 0) return result(-1);
        ssize_t n = pread(fd, line, sizeof line - 1, 0);
        close(fd);
        if (n < 2 || line[0] != '#' || line[1] != '!') return result(execve(real, arguments, variables));
    }
    size_t count = 0, n = 0;
    while (arguments && arguments[count]) count++;
    char **all = malloc((count + 8) * sizeof *all);
    if (!all) return -ENOMEM;
    all[n++] = "linux";
    if (line[0]) {
        /* A script: its interpreter, at most one argument, then the script. */
        line[strcspn(line, "\n")] = 0;
        char *program = line + 2 + strspn(line + 2, " \t");
        char *rest = program + strcspn(program, " \t");
        if (*rest) *rest++ = 0, rest += strspn(rest, " \t");
        all[n++] = "-n";
        all[n++] = (char *)path;
        all[n++] = program;
        if (*rest) all[n++] = rest;
        all[n++] = (char *)path;
    } else {
        all[n++] = "-0";
        all[n++] = arguments && arguments[0] ? arguments[0] : (char *)path;
        all[n++] = real;
    }
    for (size_t i = 1; i < count; i++) all[n++] = arguments[i];
    all[n] = 0;
    /* This program: where a package puts it, or where it was started from. */
    extern const char *delta_program_path(void);
    const char *places[] = {"/system/bin/linux", "/user/bin/linux", delta_program_path()};
    int place = 0;
    while (place < 2 && access(places[place], F_OK)) place++;
    long error = result(execve(places[place], all, variables));
    free(all);
    return error;
}

struct replacing {
    const char *path;
    char **arguments, **variables;
    long error;
};

__attribute__((used)) static void replace_there(struct replacing *all) {
    all->error = replace(all->path, all->arguments, all->variables);
}

/* `posix_spawn` and others give the new process a stack that is only large enough for the call in
 * Linux, where the kernel has its own. Ours needs more, so it brings one along. */
long linux_execve(const char *path, char **arguments, char **variables) {
    enum { SIZE = 128 * 1024 };
    struct replacing all = {path, arguments, variables, 0};
    char *stack = malloc(SIZE);
    if (!stack) return -ENOMEM;
#ifdef __x86_64__
    struct replacing *what = &all;
    /* The called function keeps rbx. */
    __asm__ volatile("mov %%rsp, %%rbx\n"
                     "mov %1, %%rsp\n"
                     "call replace_there\n"
                     "mov %%rbx, %%rsp\n"
                     : "+D"(what)
                     : "r"((uintptr_t)(stack + SIZE) & ~15ul)
                     : "rbx", "rax", "rcx", "rdx", "rsi", "r8", "r9", "r10", "r11", "memory", "cc",
                       "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7", "xmm8",
                       "xmm9", "xmm10", "xmm11", "xmm12", "xmm13", "xmm14", "xmm15");
#else
    replace_there(&all);
#endif
    /* It comes back only after an error. */
    free(stack);
    return all.error;
}

/* The name of this program as Linux keeps it, in its last folder and with at most 15 letters. */
static char program_name[16];

static void name_program(const char *name) {
    const char *last = strrchr(name, '/');
    if (last && last[1]) name = last + 1;
    size_t length = strlen(name);
    /* The lists of our system have room for a few letters more. */
    delta_call(FOREIGN, FOREIGN_NAME, (long)name, length, 0);
    snprintf(program_name, sizeof program_name, "%s", name);
}

/* `prctl` with PR_SET_NAME and PR_GET_NAME. The list of processes shows the first thread; the others
 * have the same name here. */
long own_name(char *name, int set) {
    char new[sizeof program_name] = {0};
    if (!set) return memcpy(name, program_name, sizeof program_name), 0;
    strncpy(new, name, sizeof new - 1);
    if (delta_call(GET_TID, 0, 0, 0, 0) != getpid()) return 0;
    memcpy(program_name, new, sizeof new);
    return delta_call(FOREIGN, FOREIGN_NAME, (long)new, strlen(new), 0);
}

static int fail(const char *path, long error) {
    fprintf(stderr, "linux: %s: %s\n", path, strerror(-error));
    return error == -ENOENT ? 127 : 126;
}

/* A name without a folder is looked for in PATH. */
static long find_program(const char *name, char real[PATH_LENGTH]) {
    char path[PATH_LENGTH];
    const char *next = strchr(name, '/') ? 0 : getenv("PATH");
    long kind = MISSING;
    if (!next) kind = find_file(AT_FDCWD, name, 1, real);
    while (next && kind != OTHER) {
        size_t length = strcspn(next, ":");
        int whole = snprintf(path, sizeof path, "%.*s/%s", (int)length, next, name);
        if (length && whole < (int)sizeof path) kind = find_file(AT_FDCWD, path, 1, real);
        if (!next[length]) break;
        next += length + 1;
    }
    return kind == OTHER ? 0 : kind < 0 ? kind : kind == FOLDER ? -EACCES : -ENOENT;
}

/* What a folder of the Linux system is for our system. */
static int has(const char *seen) {
    char real[PATH_LENGTH];
    long kind = find_file(AT_FDCWD, seen, 1, real);
    return kind > MISSING && !strncmp(real, linux_root, strlen(linux_root));
}

/* What `lin-compat` has written (fs/src/linux.rs, lin-compat/manager/src/options.rs) becomes
 * variables, which the programs hand on. Those that are set already stay. */
static void read_settings(void) {
    static const char *const known[][3] = {
        {"graphics=mesa", "LINUX_GL", "mesa"},
        {"files=own", "LINUX_FILES", "own"},
        {"user=root", "LINUX_USER_0", "1"},
        {"missing=tell", "LINUX_TRACE", "1"},
    };
    char text[1024];
    int fd = open("/system/etc/lin-compat.cfg", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return;
    ssize_t n = read(fd, text, sizeof text - 1);
    close(fd);
    text[n > 0 ? n : 0] = 0;
    for (char *line = strtok(text, "\r\n"); line; line = strtok(0, "\r\n"))
        for (size_t i = 0; i < sizeof known / sizeof *known; i++)
            if (!strcmp(line, known[i][0])) setenv(known[i][1], known[i][2], 0);
}

static int has_mesa(void) {
    return has("/usr/lib/x86_64-linux-gnu/libEGL_mesa.so.0") || has("/usr/lib64/libEGL_mesa.so.0") ||
           has("/usr/lib/libEGL_mesa.so.0") || has("/usr/lib/libEGL.so.1.0.0");
}

/* Before the first program for Linux, which starts others itself. */
static void prepare_system(void) {
    /* Our `sudo`, and only programs of the Linux system: ours have other options and other files.
     * With a path they still start (`/system/bin/...`). */
    setenv("PATH", OWN_FILES "/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", 1);
    setenv("SHELL", has("/bin/bash") ? "/bin/bash" : "/bin/sh", 1);
    /* Our OpenCL, OpenGL ES and GLX (`libs`), also when the system has others. LINUX_GL=mesa: of
     * these only GLX, which its own OpenGL needs here. Without a wish, Mesa is better if Hollow Star VM
     * draws for it: it has OpenGL 3.3, and ours OpenGL ES 2.0. */
    const char *wish = getenv("LINUX_GL");
    if (!wish && has_mesa() && drawing_far()) setenv("LINUX_GL", wish = "mesa", 1);
    int mesa = wish && (!strcmp(wish, "mesa") || !strcmp(wish, "mesa-cpu"));
    /* Mesa draws with the Mac around a virtual machine (drawing.c), or else with the processor. */
    if (mesa && wish[4]) setenv("GALLIUM_DRIVER", "llvmpipe", 1);
    else if (mesa && drawing_known()) {
        setenv("GALLIUM_DRIVER", "virpipe", 0);
        /* Its files of finished shaders are searched with hundreds of small calls for each one, which
         * takes far longer than to make the shaders again. */
        setenv("MESA_SHADER_CACHE_DISABLE", "true", 0);
    }
    /* Our driver of Vulkan, beside those that the system has. */
    enum { KNOWS_VULKAN = 32 };
    if (drawing_features() & KNOWS_VULKAN) setenv("VK_ADD_DRIVER_FILES", OWN_FILES "/vulkan.json", 0);
    if (!getenv("LD_LIBRARY_PATH"))
        setenv("LD_LIBRARY_PATH", mesa ? OWN_FILES "/glx" : OWN_FILES "/glx:" OWN_FILES, 1);
    if (!mesa) {
        /* Prefer our GPU-accelerated OpenGL ES 2.0 + EGL backend on both Wayland and X11. */
        setenv("GDK_GL", "gles", 0);
        setenv("QT_OPENGL", "es2", 0);
        setenv("QT_XCB_GL_INTEGRATION", "xcb_egl", 0);
        setenv("SDL_RENDER_DRIVER", "opengles2", 0);
    }
    /* The questions of Debian's packages: without `whiptail` and `dialog` debconf complains in each of
     * them that it cannot show windows, so it shall ask in plain text at once. */
    if (has("/usr/share/debconf/confmodule") && !has("/usr/bin/whiptail") && !has("/usr/bin/dialog"))
        setenv("DEBIAN_FRONTEND", "teletype", 0);
    /* Settings for our Bash, which would set the old PATH again. */
    /* Firefox asks no server who draws the title bar. The desktop does. */
    setenv("MOZ_GTK_TITLEBAR_DECORATION", "none", 0);
    unsetenv("BASH_ENV");
    unsetenv("ENV");
}

/* These change the Linux system and insist on user 0. The file server decides who may do it: every
 * administrator. */
static void check_user(void) {
    static const char *const names[] = {
        "apk",         "apt",  "apt-get",           "apt-mark",           "aptitude",
        "dpkg-divert", "dpkg", "dpkg-statoverride", "update-alternatives"};
    const char *seen = seen_path(program_path), *name = strrchr(seen, '/');
    if (!name || !strncmp(seen, "/usr/local/", 11) || seen == program_path) return;
    for (size_t i = 0; i < sizeof names / sizeof *names; i++)
        if (!strcmp(name + 1, names[i])) setenv("LINUX_USER_0", "1", 1);
}

/* The folder of the Linux system: a variable, or what the program Linux has written. */
static void find_root(void) {
    static char line[PATH_LENGTH];
    if (getenv("LINUX_ROOT")) {
        linux_root = getenv("LINUX_ROOT");
        return;
    }
    int fd = open("/system/etc/linux-root", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return;
    ssize_t n = read(fd, line, sizeof line - 1);
    close(fd);
    line[n > 0 ? n : 0] = 0;
    /* The other lines have those that are not in use. */
    size_t length = strcspn(line, "\r\n");
    while (length > 1 && line[length - 1] == '/') length--;
    line[length] = 0;
    if (length > 1 && line[0] == '/') linux_root = line;
}

static const char usage[] =
    "Usage: linux [options] [program] [arguments]\n"
    "Runs a program made for Linux, or a shell.\n"
    "  -r           show user 0 to the program, which gives it no rights\n"
    "  -d <folder>  use the Linux system in this folder\n"
    "  -w <folder>  start in this folder\n"
    "  -g own|mesa  OpenGL and Vulkan of Hollow Star OS or of the Linux system; mesa-cpu\n"
    "               lets the processor draw. Without this, the faster one is taken\n"
    "  -i           hide the files of Hollow Star OS but your folder; -a shows them\n"
    "  -t           tell which system calls are missing; -T shows all calls\n"
    "  -c <line>    run a line with the shell\n"
    "  -u           update the Linux system with its package manager\n"
    "  -m           install its OpenGL and Vulkan (Mesa) with its package manager\n"
    "  -f           add manuals, languages and the usual programs of Debian\n"
    "lin-compat turns this on, installs systems and changes the defaults.\n";

static int complain(const char *text) {
    fprintf(stderr, "linux: %s\n", text);
    return 2;
}

int main(int count, char **arguments) {
    static char *shell[] = {"linux", "/bin/sh", 0, 0, 0};
    static char *full[] = {"linux", "/bin/sh", OWN_FILES "/debian-full", 0};
    /* The first package manager that the system has. */
#define HAS "has() { command -v $1 > /dev/null; }\n"
/* First what an update left behind that did not come to its end, else apt refuses to do more. */
#define APT "if has apt-get; then dpkg --configure -a; apt-get update && apt-get -f install && apt-get "
#define NONE "else echo 'linux: no known package manager is in this system' >&2; exit 1; fi\n"
    static char update[] = HAS APT "dist-upgrade\n"
                               "elif has apk; then apk upgrade -U\n"
                               "elif has dnf; then dnf upgrade\n"
                               "elif has pacman; then pacman -Syu\n"
                               "elif has zypper; then zypper dup\n"
                               "elif has xbps-install; then xbps-install -Su\n" NONE;
    static char mesa[] =
        HAS APT "install libgl1 libgl1-mesa-dri libglx-mesa0"
            " libegl1 libegl-mesa0 libgles2 libvulkan1 mesa-vulkan-drivers\n"
            "elif has apk; then apk add -U mesa-gl mesa-egl mesa-gles mesa-dri-gallium vulkan-loader"
            " mesa-vulkan-swrast\n"
            "elif has dnf; then dnf install mesa-dri-drivers mesa-libGL mesa-libEGL"
            " mesa-vulkan-drivers\n"
            "elif has pacman; then pacman -S --needed mesa vulkan-swrast\n" NONE;
    struct loaded program, linker = {0};
    char *shown = 0, *start = 0, *script = 0;
    if (count > 3 && !strcmp(arguments[1], "-0")) {
        shown = arguments[2];
        arguments += 2, count -= 2;
    }
    while (!shown && count > 1 && arguments[1][0] == '-') {
        char option = arguments[1][1], *value = count > 2 ? arguments[2] : 0;
        if (!option || (arguments[1][2] && option != '-')) return complain("one option at a time");
        arguments++, count--;
        if (option == '-' && !arguments[0][2]) break;
        if (strchr("dwgcn", option)) {
            if (!value) return complain("an option needs a value");
            arguments++, count--;
        }
        switch (option) {
        case 'r': setenv("LINUX_USER_0", "1", 1); break;
        case 'd':
            if (value[0] != '/' || !value[1]) return complain("-d needs a whole path");
            setenv("LINUX_ROOT", value, 1);
            break;
        case 'w': start = value; break;
        case 'n': script = value; break; /* from `replace` */
        case 'g':
            if (strcmp(value, "own") && strcmp(value, "mesa") && strcmp(value, "mesa-cpu"))
                return complain("-g own, -g mesa or -g mesa-cpu");
            setenv("LINUX_GL", value, 1);
            unsetenv("LD_LIBRARY_PATH");
            break;
        case 'i': setenv("LINUX_FILES", "own", 1); break;
        case 'a': setenv("LINUX_FILES", "all", 1); break;
        case 't': setenv("LINUX_TRACE", "1", 1); break;
        case 'T': setenv("LINUX_TRACE", "2", 1); break;
        case 'c': shell[2] = "-c", shell[3] = value; break;
        case 'f': setenv("LINUX_USER_0", "1", 1); shell[2] = full[2]; break;
        case 'm': setenv("LINUX_USER_0", "1", 1); shell[2] = "-c", shell[3] = mesa; break;
        case 'u': setenv("LINUX_USER_0", "1", 1); shell[2] = "-c", shell[3] = update; break;
        default: fputs(usage, stderr); return strcmp(arguments[0], "--help") ? 2 : 0;
        }
    }
    enum { ASK = 2 };
    if (!delta_call(FOREIGN, FOREIGN_SWITCH, ASK, 0, 0)) {
        fprintf(stderr, "linux: programs made for Linux are turned off. An administrator turns them on "
                        "with: lin-compat on\n");
        return 126;
    }
    find_root();
    if (!shown) read_settings();
    if (shell[2] || count < 2) {
        if (!has("/usr/bin") && !has("/bin")) {
            fprintf(stderr, "linux: there is no Linux system in %s. Install one with: lin-compat install\n",
                    linux_root);
            return 127;
        }
        if (!shell[2] && has("/bin/bash")) shell[1] = "/bin/bash";
        arguments = shell;
        for (count = 2; shell[count]; count++) {}
    }
    if (start) {
        char real[PATH_LENGTH];
        long kind = find_file(AT_FDCWD, start, 1, real);
        if (kind != FOLDER) return fail(start, kind < 0 ? kind : -ENOENT);
        if (chdir(real)) return fail(start, -errno);
    }
    arguments++, count--;
    if (!shown) prepare_system();
    long error = find_program(arguments[0], program_path);
    if (error) return fail(arguments[0], error);
    if (!shown && !is_linux_program(program_path)) {
        /* A script, or a program of ours. */
        arguments[0] = (char *)seen_path(program_path);
        return fail(program_path, linux_execve(arguments[0], arguments, environ));
    }
    if (shown) arguments[0] = shown;
    check_user();
    /* From here on memory at any address can be used. */
    error = delta_call(FOREIGN, FOREIGN_HANDLER, (long)linux_entry, OWN_START, OWN_END);
    if (!error) use_own_stack();
    linux_watch_waiting();
    if (!error) error = load(program_path, ANYWHERE, &program);
    if (error) return fail(program_path, error);
    name_program(script ? script : arguments[0][0] == '-' ? arguments[0] + 1 : arguments[0]);
    set_break(program.end);
    uintptr_t entry = program.entry;
    if (program.interpreter[0]) {
        char path[PATH_LENGTH];
        error = find_program(program.interpreter, path);
        if (!error) error = load(path, 0, &linker);
        if (error) return fail(program.interpreter, error);
        entry = linker.entry;
    }
    long stack = delta_call(VM_ALLOCATE, STACK_SIZE / PAGE, 0, 0, 0);
    if (stack < 0) return fail(program_path, stack);
    first_stack = stack;
    uintptr_t top = fill_stack(stack + STACK_SIZE, count, arguments, &program, linker.base);
    __asm__ volatile("mov %0, %%rsp\n"
                     "xor %%edx, %%edx\n"
                     "xor %%ebp, %%ebp\n"
                     "jmp *%1\n"
                     :
                     : "r"(top), "r"(entry)
                     : "memory", "rdx");
    __builtin_unreachable();
}

#else

/* TODO(TBA-15): `int 0x80` and thread pointers in `gs` of 32-bit programs. */
long delta_call(long number, long a, long b, long c, long d) {
    (void)number, (void)a, (void)b, (void)c, (void)d;
    return -ENOSYS;
}

int main(void) {
    fprintf(stderr, "linux: only on 64-bit computers so far\n");
    return 1;
}

#endif
