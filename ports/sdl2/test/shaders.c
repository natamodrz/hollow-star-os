/*
  Shaders: shows and checks OpenGL ES 2.0 (libGLESv2) in SDL 2 on Hollow Star OS.
  Copyright (C) 2026 Hollow Star OS authors. zlib license, like SDL (see ports/sdl2/README.md).

    Shaders              a window with moving pictures: water, shadows, motion blur, a mirror and a
                         landscape. Left and Right or a click change the picture, Esc ends.
    Shaders --selftest   no window: the language of shaders, targets and textures, drawn by the
                         processor; prints "GLES2 OK" when everything is right.
    Shaders --opengl N   every picture drawn by the processor and (in a virtual machine) by the other
                         computer, compared, then SDL_Renderer over OpenGL ES 2.0, then the window for
                         N seconds, then "SDL GLES2 OK".
*/
#include <SDL.h>
#include <SDL_opengles2.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define WIDTH 640
#define HEIGHT 400

extern void delta_gl2_set_framebuffer(uint32_t *pixels, int w, int h);
extern void delta_gl2_reset(void);

static int check(int ok, const char *what)
{
    if (!ok) {
        printf("WRONG: %s\n", what);
    }
    return ok;
}

/* ---------- Helpers ---------- */

static GLuint shader(GLenum kind, const char *source, int quiet)
{
    GLuint name = glCreateShader(kind);
    GLint fine = 0;
    glShaderSource(name, 1, &source, NULL);
    glCompileShader(name);
    glGetShaderiv(name, GL_COMPILE_STATUS, &fine);
    if (!fine) {
        char log[512];
        glGetShaderInfoLog(name, sizeof(log), NULL, log);
        if (!quiet) {
            printf("Shader: %s\n", log);
        }
        glDeleteShader(name);
        return 0;
    }
    return name;
}

static GLuint now; /* the program in use */

static GLuint program(const char *corners, const char *pixels)
{
    GLuint name = glCreateProgram(), a = shader(GL_VERTEX_SHADER, corners, 0), b = shader(GL_FRAGMENT_SHADER, pixels, 0);
    GLint fine = 0;
    if (a && b) {
        glAttachShader(name, a);
        glAttachShader(name, b);
        glBindAttribLocation(name, 0, "place");
        glBindAttribLocation(name, 1, "normal");
        glLinkProgram(name);
        glGetProgramiv(name, GL_LINK_STATUS, &fine);
        if (!fine) {
            char log[512];
            glGetProgramInfoLog(name, sizeof(log), NULL, log);
            printf("Program: %s\n", log);
        }
    }
    glDeleteShader(a);
    glDeleteShader(b);
    if (!fine) {
        glDeleteProgram(name);
        return 0;
    }
    return name;
}

static void use(GLuint name) { glUseProgram(now = name); }
static GLint at(const char *name) { return glGetUniformLocation(now, name); }

static void multiply(float *out, const float *a, const float *b)
{
    float all[16];
    int c, i, k;
    for (c = 0; c < 4; c++) {
        for (i = 0; i < 4; i++) {
            all[c * 4 + i] = 0;
            for (k = 0; k < 4; k++) {
                all[c * 4 + i] += a[k * 4 + i] * b[c * 4 + k];
            }
        }
    }
    memcpy(out, all, sizeof(all));
}

/* What an eye at `x, y, z` sees that looks at 0, 0, 0. `zoom`: larger numbers see less. */
static void seen(float *out, float x, float y, float z, float zoom, float wide)
{
    const float near = 0.5f, far = 40, size = SDL_sqrtf(x * x + y * y + z * z), flat = SDL_sqrtf(x * x + z * z);
    const float f[3] = { -x / size, -y / size, -z / size }, s[3] = { z / flat, 0, -x / flat };
    const float u[3] = { s[1] * f[2] - s[2] * f[1], s[2] * f[0] - s[0] * f[2], s[0] * f[1] - s[1] * f[0] };
    const float view[16] = { s[0], u[0], -f[0], 0, s[1], u[1], -f[1], 0, s[2], u[2], -f[2], 0, 0, 0, -size, 1 };
    const float lens[16] = { zoom / wide, 0, 0, 0, 0, zoom, 0, 0, 0, 0, (far + near) / (near - far), -1,
                             0, 0, 2 * far * near / (near - far), 0 };
    multiply(out, lens, view);
}

#define FLOATS "#ifdef GL_ES\nprecision highp float;\n#endif\n"
/* The whole target, with `v` from 0 to 1. */
#define WHOLE "attribute vec2 place; varying vec2 v;\nvoid main() { v = place * 0.5 + 0.5; gl_Position = vec4(place, 0.0, 1.0); }"

static void draw_whole(void)
{
    static const GLfloat corners[8] = { -1, -1, 1, -1, -1, 1, 1, 1 };
    glBindBuffer(GL_ARRAY_BUFFER, 0);
    glDisableVertexAttribArray(1);
    glEnableVertexAttribArray(0);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, corners);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
}

static GLuint box_buffer;

static void draw_box(void)
{
    if (!box_buffer) {
        GLfloat all[36][6];
        int side, k, n;
        for (side = 0; side < 6; side++) {
            const int axis = side / 2, u = (axis + 1) % 3, v = (axis + 2) % 3;
            const float way = side % 2 ? -1.0f : 1.0f;
            static const int order[6][2] = { { 0, 0 }, { 1, 0 }, { 1, 1 }, { 0, 0 }, { 1, 1 }, { 0, 1 } };
            for (k = 0; k < 6; k++) {
                GLfloat *to = all[side * 6 + k];
                for (n = 0; n < 6; n++) {
                    to[n] = 0;
                }
                to[axis] = to[3 + axis] = way;
                to[u] = (float)(order[k][0] * 2 - 1) * way;
                to[v] = (float)(order[k][1] * 2 - 1);
            }
        }
        glGenBuffers(1, &box_buffer);
        glBindBuffer(GL_ARRAY_BUFFER, box_buffer);
        glBufferData(GL_ARRAY_BUFFER, sizeof(all), all, GL_STATIC_DRAW);
    }
    glBindBuffer(GL_ARRAY_BUFFER, box_buffer);
    glEnableVertexAttribArray(0);
    glEnableVertexAttribArray(1);
    glVertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, 24, (void *)0);
    glVertexAttribPointer(1, 3, GL_FLOAT, GL_FALSE, 24, (void *)12);
    glDrawArrays(GL_TRIANGLES, 0, 36);
}

static GLuint texture(GLenum kind, GLint wrap, GLint filter)
{
    GLuint name;
    glGenTextures(1, &name);
    glBindTexture(kind, name);
    glTexParameteri(kind, GL_TEXTURE_WRAP_S, wrap);
    glTexParameteri(kind, GL_TEXTURE_WRAP_T, wrap);
    glTexParameteri(kind, GL_TEXTURE_MIN_FILTER, filter);
    glTexParameteri(kind, GL_TEXTURE_MAG_FILTER, filter);
    return name;
}

/* ---------- Pictures ---------- */

/* Made at the first drawing. */
static struct
{
    GLuint water, shadow, lit, object, blur, mirror, land;
    GLuint depth, depth_target, color, color_depth, color_target, sky, land_places, land_order;
} made;

static void forget(void)
{
    SDL_zero(made);
    box_buffer = 0;
}

static void water(float t)
{
    if (!made.water) {
        made.water = program(WHOLE,
            FLOATS "varying vec2 v; uniform float time;\n"
            "float waves(vec2 q) {\n"
            "    float sum = 0.0, size = 0.5;\n"
            "    for (int i = 0; i < 5; i++) {\n"
            "        sum += size * sin(q.x * 2.3 + time + float(i) * 1.7) * cos(q.y * 2.1 - time * 0.7);\n"
            "        q = mat2(0.8, -0.6, 0.6, 0.8) * q * 1.8;\n"
            "        size *= 0.5;\n"
            "    }\n"
            "    return sum;\n"
            "}\n"
            "vec3 sky(vec3 d) {\n"
            "    vec3 sun = normalize(vec3(0.2, 0.25, -1.0));\n"
            "    float near = max(dot(d, sun), 0.0);\n"
            "    return mix(vec3(0.95, 0.7, 0.45), vec3(0.15, 0.35, 0.7), sqrt(clamp(d.y * 1.6, 0.0, 1.0)))\n"
            "        + vec3(1.0, 0.8, 0.5) * (pow(near, 900.0) * 2.0 + pow(near, 12.0) * 0.25);\n"
            "}\n"
            "void main() {\n"
            "    vec3 d = normalize(vec3((v.x - 0.5) * 1.6, v.y - 0.62, -1.0));\n"
            "    if (d.y >= -0.002) { gl_FragColor = vec4(sky(d), 1.0); return; }\n"
            "    vec2 q = d.xz * (-0.9 / d.y) + vec2(0.0, -time * 0.4);\n"
            "    float e = 0.03, h = waves(q), far = 1.0 / (1.0 + 0.02 / (d.y * d.y));\n"
            "    vec3 n = normalize(vec3((h - waves(q + vec2(e, 0.0))) * far, e * 2.5, (h - waves(q + vec2(0.0, e))) * far));\n"
            "    vec3 r = reflect(d, n);\n"
            "    float mirror = 0.04 + 0.96 * pow(1.0 - max(dot(n, -d), 0.0), 5.0);\n"
            "    gl_FragColor = vec4(mix(vec3(0.01, 0.12, 0.17) + 0.05 * h, sky(vec3(r.x, abs(r.y), r.z)), mirror), 1.0);\n"
            "}");
    }
    use(made.water);
    glUniform1f(at("time"), t);
    draw_whole();
}

/* Boxes: size x, y, z, place x, y, z. */
static const float BOXES[5][6] = {
    { 6, 0.1f, 6, 0, -1.1f, 0 }, { 0.8f, 1, 0.8f, 0, 0, 0 }, { 0.4f, 0.4f, 0.4f, 1.9f, -0.6f, 1.2f },
    { 0.3f, 0.9f, 0.3f, -1.8f, -0.1f, 0.6f }, { 0.5f, 0.5f, 0.5f, 0.3f, -0.5f, -2.1f },
};
static const float COLORS[5][3] = {
    { 0.62f, 0.68f, 0.6f }, { 0.96f, 0.7f, 0.1f }, { 0.3f, 0.55f, 0.95f }, { 0.85f, 0.3f, 0.3f }, { 0.4f, 0.8f, 0.5f },
};

static void place_box(float *out, int i, float turn)
{
    const float *b = BOXES[i], c = SDL_cosf(i ? turn : 0), s = SDL_sinf(i ? turn : 0);
    const float all[16] = { b[0] * c, 0, -b[0] * s, 0, 0, b[1], 0, 0, b[2] * s, 0, b[2] * c, 0, b[3], b[4], b[5], 1 };
    memcpy(out, all, sizeof(all));
}

static void shadows(float t)
{
    GLint target, view[4];
    float light[16], eye[16], box[16];
    const float lamp[3] = { 5 * SDL_cosf(t * 0.5f), 6, 5 * SDL_sinf(t * 0.5f) };
    int i;
    if (!made.shadow) {
        made.shadow = program("attribute vec3 place; uniform mat4 seen, box;\nvoid main() { gl_Position = seen * (box * vec4(place, 1.0)); }",
                              FLOATS "void main() { gl_FragColor = vec4(1.0); }");
        made.lit = program(
            "attribute vec3 place, normal; uniform mat4 seen, box, light; varying vec3 n, p; varying vec4 q;\n"
            "void main() {\n"
            "    vec4 at = box * vec4(place, 1.0);\n"
            "    p = at.xyz; n = (box * vec4(normal, 0.0)).xyz; q = light * at; gl_Position = seen * at;\n"
            "}",
            FLOATS "varying vec3 n, p; varying vec4 q; uniform sampler2D depths; uniform vec3 color, lamp;\n"
            "void main() {\n"
            "    vec3 k = q.xyz / q.w * 0.5 + 0.5; float sum = 0.0;\n"
            "    for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++)\n"
            "        sum += texture2D(depths, k.xy + vec2(x, y) / 512.0).r < k.z ? 0.0 : 1.0;\n"
            "    vec3 way = normalize(lamp - p);\n"
            "    float lit = max(dot(normalize(n), way), 0.0) * sum / 9.0;\n"
            "    gl_FragColor = vec4(color * (0.25 + 0.85 * lit), 1.0);\n"
            "}");
        made.depth = texture(GL_TEXTURE_2D, GL_CLAMP_TO_EDGE, GL_NEAREST);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_DEPTH_COMPONENT, 512, 512, 0, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT, NULL);
        glGenFramebuffers(1, &made.depth_target);
    }
    glGetIntegerv(GL_FRAMEBUFFER_BINDING, &target);
    glGetIntegerv(GL_VIEWPORT, view);
    seen(light, lamp[0], lamp[1], lamp[2], 1.6f, 1);
    seen(eye, 4.5f, 3.6f, 6, 1.7f, (float)view[2] / (float)view[3]);
    glEnable(GL_DEPTH_TEST);
    glEnable(GL_CULL_FACE);

    glBindFramebuffer(GL_FRAMEBUFFER, made.depth_target);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, made.depth, 0);
    glViewport(0, 0, 512, 512);
    glClear(GL_DEPTH_BUFFER_BIT);
    glEnable(GL_POLYGON_OFFSET_FILL);
    glPolygonOffset(2, 4);
    use(made.shadow);
    glUniformMatrix4fv(at("seen"), 1, GL_FALSE, light);
    for (i = 0; i < 5; i++) {
        place_box(box, i, t);
        glUniformMatrix4fv(at("box"), 1, GL_FALSE, box);
        draw_box();
    }
    glDisable(GL_POLYGON_OFFSET_FILL);

    glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target);
    glViewport(view[0], view[1], view[2], view[3]);
    glClearColor(0.07f, 0.1f, 0.15f, 1);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    use(made.lit);
    glBindTexture(GL_TEXTURE_2D, made.depth);
    glUniformMatrix4fv(at("seen"), 1, GL_FALSE, eye);
    glUniformMatrix4fv(at("light"), 1, GL_FALSE, light);
    glUniform3fv(at("lamp"), 1, lamp);
    for (i = 0; i < 5; i++) {
        place_box(box, i, t);
        glUniformMatrix4fv(at("box"), 1, GL_FALSE, box);
        glUniform3fv(at("color"), 1, COLORS[i]);
        draw_box();
    }
    glDisable(GL_DEPTH_TEST);
    glDisable(GL_CULL_FACE);
}

/* The picture before goes into a texture, and each pixel is drawn along the way that it has moved. */
static void motion_blur(float t)
{
    GLint target, view[4];
    glGetIntegerv(GL_FRAMEBUFFER_BINDING, &target);
    glGetIntegerv(GL_VIEWPORT, view);
    if (!made.blur) {
        made.blur = program(WHOLE,
            FLOATS "varying vec2 v; uniform sampler2D picture; uniform float turn, wide;\n"
            "void main() {\n"
            "    vec2 middle = (v - 0.5) * vec2(wide, 1.0); vec3 sum = vec3(0.0);\n"
            "    vec2 way = vec2(-middle.y, middle.x) * turn / vec2(wide, 1.0);\n"
            "    for (int i = 0; i < 16; i++) sum += texture2D(picture, v + way * (float(i) / 15.0 - 0.5)).rgb;\n"
            "    gl_FragColor = vec4(sum / 16.0, 1.0);\n"
            "}");
        made.color = texture(GL_TEXTURE_2D, GL_CLAMP_TO_EDGE, GL_LINEAR);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_RGB, WIDTH, HEIGHT, 0, GL_RGB, GL_UNSIGNED_BYTE, NULL);
        glGenRenderbuffers(1, &made.color_depth);
        glBindRenderbuffer(GL_RENDERBUFFER, made.color_depth);
        glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT16, WIDTH, HEIGHT);
        glGenFramebuffers(1, &made.color_target);
        glBindFramebuffer(GL_FRAMEBUFFER, made.color_target);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, made.color, 0);
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, made.color_depth);
    }
    glBindFramebuffer(GL_FRAMEBUFFER, made.color_target);
    glViewport(0, 0, WIDTH, HEIGHT);
    shadows(t);
    glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target);
    glViewport(view[0], view[1], view[2], view[3]);
    use(made.blur);
    glBindTexture(GL_TEXTURE_2D, made.color);
    glUniform1f(at("turn"), 0.35f * SDL_sinf(t * 1.3f));
    glUniform1f(at("wide"), (float)view[2] / (float)view[3]);
    draw_whole();
}

static void mirror(float t)
{
    if (!made.mirror) {
        int side, x, y;
        made.mirror = program(WHOLE,
            FLOATS "varying vec2 v; uniform samplerCube sky; uniform float time, wide;\n"
            "float thing(vec3 p) {\n"
            "    float a = length(p) - 0.9, turn = time * 0.7;\n"
            "    vec3 q = p - vec3(1.35 * cos(turn), 0.35 * sin(time), 1.35 * sin(turn));\n"
            "    float b = length(q) - 0.4, k = clamp(0.5 + (b - a) / 0.6, 0.0, 1.0);\n"
            "    return mix(b, a, k) - 0.3 * k * (1.0 - k);\n"
            "}\n"
            "void main() {\n"
            "    vec3 from = vec3(0.0, 0.0, 4.0), d = normalize(vec3((v.x - 0.5) * wide, v.y - 0.5, -1.1)), p = from;\n"
            "    float far = 0.0; bool hit = false;\n"
            "    for (int i = 0; i < 40; i++) {\n"
            "        float s = thing(p);\n"
            "        if (s < 0.004) { hit = true; break; }\n"
            "        far += s; if (far > 9.0) break;\n"
            "        p = from + d * far;\n"
            "    }\n"
            "    vec3 color = textureCube(sky, d).rgb * 0.7;\n"
            "    if (hit) {\n"
            "        vec2 e = vec2(0.01, 0.0);\n"
            "        vec3 n = normalize(vec3(thing(p + e.xyy) - thing(p - e.xyy), thing(p + e.yxy) - thing(p - e.yxy),\n"
            "                                thing(p + e.yyx) - thing(p - e.yyx)));\n"
            "        color = textureCube(sky, reflect(d, n)).rgb * vec3(1.0, 0.85, 0.5) + 0.3 * pow(1.0 + dot(d, n), 3.0);\n"
            "    }\n"
            "    gl_FragColor = vec4(color, 1.0);\n"
            "}");
        made.sky = texture(GL_TEXTURE_CUBE_MAP, GL_CLAMP_TO_EDGE, GL_LINEAR);
        for (side = 0; side < 6; side++) {
            static GLubyte all[32 * 32 * 3];
            for (y = 0; y < 32; y++) {
                for (x = 0; x < 32; x++) {
                    GLubyte *to = all + (y * 32 + x) * 3;
                    const int light = (x / 4 + y / 4) % 2;
                    const int up = side == 2 ? 255 : side == 3 ? 40 : 230 - y * 6;
                    to[0] = (GLubyte)(side == 3 ? 30 + light * 60 : up / 3 + light * 20);
                    to[1] = (GLubyte)(side == 3 ? 40 + light * 70 : up / 2 + light * 20);
                    to[2] = (GLubyte)(side == 3 ? 50 + light * 90 : up * 9 / 10 + light * 20);
                }
            }
            glTexImage2D(GL_TEXTURE_CUBE_MAP_POSITIVE_X + (GLenum)side, 0, GL_RGB, 32, 32, 0, GL_RGB, GL_UNSIGNED_BYTE, all);
        }
    }
    {
        GLint view[4];
        glGetIntegerv(GL_VIEWPORT, view);
        use(made.mirror);
        glUniform1f(at("wide"), (float)view[2] / (float)view[3]);
    }
    glBindTexture(GL_TEXTURE_CUBE_MAP, made.sky);
    glUniform1f(at("time"), t);
    draw_whole();
}

#define LAND 64

static void landscape(float t)
{
    float eye[16];
    GLint view[4];
    if (!made.land) {
        static GLubyte places[LAND * LAND * 2];
        static GLushort order[(LAND - 1) * (LAND - 1) * 6];
        GLushort *to = order;
        int x, y;
        made.land = program(
            "attribute vec2 place; uniform mat4 seen; uniform float time; varying vec3 p;\n"
            "float high(vec2 q) { return 0.5 * sin(q.x * 1.7 + time) * cos(q.y * 1.3) + 0.25 * sin(q.x * 3.1 - q.y * 2.7 + time * 1.7); }\n"
            "void main() { vec2 q = (place - 0.5) * 7.0; p = vec3(q.x, high(q), q.y); gl_Position = seen * vec4(p, 1.0); }",
            "#extension GL_OES_standard_derivatives : enable\n" FLOATS
            "varying vec3 p; uniform vec4 lamps[3];\n"
            "void main() {\n"
            "    vec3 n = normalize(cross(dFdy(p), dFdx(p))), sum = vec3(0.05, 0.06, 0.1);\n"
            "    if (n.y < 0.0) n = -n;\n"
            "    for (int i = 0; i < 3; i++) {\n"
            "        vec3 way = lamps[i].xyz - p;\n"
            "        vec3 color = 0.5 + 0.5 * cos(lamps[i].w + vec3(0.0, 2.1, 4.2));\n"
            "        sum += color * max(dot(n, normalize(way)), 0.0) * 2.2 / (1.0 + dot(way, way));\n"
            "    }\n"
            "    gl_FragColor = vec4(sum, 1.0);\n"
            "}");
        for (y = 0; y < LAND; y++) {
            for (x = 0; x < LAND; x++) {
                places[(y * LAND + x) * 2] = (GLubyte)(x * 255 / (LAND - 1));
                places[(y * LAND + x) * 2 + 1] = (GLubyte)(y * 255 / (LAND - 1));
                if (x + 1 < LAND && y + 1 < LAND) {
                    const GLushort first = (GLushort)(y * LAND + x);
                    *to++ = first; *to++ = first + LAND; *to++ = first + 1;
                    *to++ = first + 1; *to++ = first + LAND; *to++ = first + LAND + 1;
                }
            }
        }
        glGenBuffers(1, &made.land_places);
        glBindBuffer(GL_ARRAY_BUFFER, made.land_places);
        glBufferData(GL_ARRAY_BUFFER, sizeof(places), places, GL_STATIC_DRAW);
        glGenBuffers(1, &made.land_order);
        glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, made.land_order);
        glBufferData(GL_ELEMENT_ARRAY_BUFFER, sizeof(order), order, GL_STATIC_DRAW);
    }
    glGetIntegerv(GL_VIEWPORT, view);
    seen(eye, 4 * SDL_cosf(t * 0.2f), 3, 4 * SDL_sinf(t * 0.2f), 1.5f, (float)view[2] / (float)view[3]);
    glEnable(GL_DEPTH_TEST);
    glClearColor(0.03f, 0.04f, 0.07f, 1);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    use(made.land);
    glUniformMatrix4fv(at("seen"), 1, GL_FALSE, eye);
    glUniform1f(at("time"), t);
    {
        GLfloat lamps[12];
        int i;
        for (i = 0; i < 3; i++) {
            const float turn = t * (0.6f + 0.2f * (float)i) + (float)i * 2.1f;
            lamps[i * 4] = 2.0f * SDL_cosf(turn);
            lamps[i * 4 + 1] = 1.1f;
            lamps[i * 4 + 2] = 2.0f * SDL_sinf(turn);
            lamps[i * 4 + 3] = (float)i * 2.1f;
        }
        glUniform4fv(at("lamps"), 3, lamps);
    }
    glDisableVertexAttribArray(1);
    glEnableVertexAttribArray(0);
    glBindBuffer(GL_ARRAY_BUFFER, made.land_places);
    glVertexAttribPointer(0, 2, GL_UNSIGNED_BYTE, GL_TRUE, 0, (void *)0);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, made.land_order);
    glDrawElements(GL_TRIANGLES, (LAND - 1) * (LAND - 1) * 6, GL_UNSIGNED_SHORT, (void *)0);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, 0);
    glDisable(GL_DEPTH_TEST);
}

static const struct { const char *name; void (*draw)(float time); } SCENES[] = {
    { "Water", water }, { "Shadows", shadows }, { "Motion blur", motion_blur }, { "Mirror", mirror },
    { "Landscape", landscape },
};
#define SCENE_COUNT ((int)SDL_arraysize(SCENES))

/* ---------- The language ---------- */

/* Declarations, what gives the color `r`, and what it has to be. */
static const struct { const char *before, *code; float want[4]; } LANGUAGE[] = {
    { "", "r = vec4(v, 0.0, 1.0);", { 9.5f / 16, 5.5f / 16, 0, 1 } },
    { "", "r = vec4(gl_FragCoord.xy / 16.0, gl_FragCoord.z, gl_FragCoord.w);", { 9.5f / 16, 5.5f / 16, 0.5f, 1 } },
    { "", "r.wzyx = vec4(0.1, 0.2, 0.3, 0.4); r.xy = r.yx;", { 0.3f, 0.4f, 0.2f, 0.1f } },
    { "", "r = vec4(m3 * vec3(0.1, 0.02, 0.003) / 2.0, 1.0);", { 0.1005f, 0.162f, 0.225f, 1 } },
    { "", "r = vec4(vec3(0.1, 0.02, 0.003) * m3 / 2.0, 1.0);", { 0.0745f, 0.259f, 0.445f, 1 } },
    { "", "mat3 a = m3 * m3; r = vec4(a[0] / 100.0, a[2].y / 200.0);", { 0.3f, 0.36f, 0.45f, 0.67f } },
    { "", "mat2 a = mat2(0.1, 0.2, 0.3, 0.4); a[1] = vec2(0.5, 0.6); a[0][1] = 0.7; r = vec4(a[0], a[1]);", { 0.1f, 0.7f, 0.5f, 0.6f } },
    { "", "float s = 0.0; for (int i = 0; i < 10; i++) { if (i == two) continue; if (i > 4) break; s += float(i); } r = vec4(s / 10.0);", { 0.8f, 0.8f, 0.8f, 0.8f } },
    { "", "float a[3]; a[0] = 0.1; a[1] = 0.2; a[2] = 0.3; a[two] = 0.9; r = vec4(a[0], numbers[two + 1], a[2], a[two - 1]);", { 0.1f, 0.4f, 0.9f, 0.2f } },
    { "struct L { vec3 c; float p; };\nL f(L x) { x.c *= 2.0; x.p = 0.3; return x; }", "L a = L(vec3(0.1, 0.2, 0.3), 1.0); L b = f(a); r = vec4(b.c.x, a.c.y, b.p, a.p);", { 0.2f, 0.2f, 0.3f, 1 } },
    { "float f(float x) { for (int i = 0; i < 8; i++) { x += 0.1; if (x > 0.55) return x; } return 0.0; }", "r = vec4(f(0.0), f(0.4 * one), 0.0, 1.0);", { 0.6f, 0.6f, 0, 1 } },
    { "void f(inout vec2 a, out float b, const in float c) { a += c; b = a.x; }", "vec2 q = vec2(0.1, 0.2); float z = 0.0; f(q, z, 0.3); r = vec4(q, z, 1.0);", { 0.4f, 0.5f, 0.4f, 1 } },
    { "", "r = vec4(sin(one), cos(one), tan(0.5 * one), exp(-one));", { 0.84147f, 0.5403f, 0.5463f, 0.36788f } },
    { "", "r = vec4(asin(0.5 * one) * 0.5, acos(0.5 * one) * 0.5, atan(one) * 0.5, atan(one, -one) * 0.25);", { 0.2618f, 0.5236f, 0.3927f, 0.58905f } },
    { "", "r = vec4(pow(0.5 * one, 3.0), log(2.0 * one), exp2(-2.0 * one), log2(1.5 * one));", { 0.125f, 0.6931f, 0.25f, 0.585f } },
    { "", "r = vec4(smoothstep(0.0, 1.0, 0.25 * one), inversesqrt(4.0 * one), mod(-0.3 * one, 1.0), mix(0.2, 0.4, 0.5 * one));", { 0.15625f, 0.5f, 0.7f, 0.3f } },
    { "", "r = vec4(abs(refract(normalize(vec3(1.0, -1.0, 0.0) * one), vec3(0.0, 1.0, 0.0), 0.5)), length(vec2(0.3, 0.4) * one));", { 0.35355f, 0.93541f, 0, 0.5f } },
    { "", "bvec3 b = lessThan(vec3(0.1, 0.5, 0.3) * one, vec3(0.2, 0.4, 0.3)); r = vec4(b.x ? 1.0 : 0.0, b.y, b.z, any(b) && !all(b));", { 1, 0, 0, 1 } },
    { "", "ivec2 i = ivec2(7, -7) / 2; r = vec4(float(i.x) / 10.0, -float(i.y) / 10.0, float(7 * two) / 20.0, int(2.9 * one) == 2);", { 0.3f, 0.3f, 0.7f, 1 } },
    { "#define SQ(x) ((x) * (x))\n#if defined(SQ) && !defined(B) && 3 * 2 == 6\n#define C SQ(0.5)\n#else\n#define C 0.0\n#endif", "r = vec4(C, SQ(0.5 + 0.2), __VERSION__ == 100, 1.0);", { 0.25f, 0.49f, 1, 1 } },
    { "#extension GL_OES_standard_derivatives : enable\n", "r = vec4(dFdx(v.x) * 8.0, dFdy(v.y) * 8.0, fwidth(v.x + v.y) * 4.0, 1.0);", { 0.5f, 0.5f, 0.5f, 1 } },
    { "", "r = vec4(1.0); if (gl_FragCoord.x < 5.0) discard; r.y = 0.5; r.z = gl_FrontFacing ? 0.8 : 0.1;", { 1, 0.5f, 0.8f, 1 } },
};

static const char *const MISTAKES[] = {
    "void main() { x = 1.0; }", "void main() { float a = 1; }", "void main() { vec3 a = vec2(1.0); }",
    "void main() { gl_FragColor = vec4(1.0) }", "uniform float u; void main() { u = 1.0; }",
    "void main() { gl_FragColor = nothing(1.0); }", "float f(float x) { return f(x); } void main() { f(1.0); }",
    "void main() { float a[2]; a[5] = 1.0; }", "",
};

static int close_to(const GLubyte *pixel, const float *want)
{
    int i;
    for (i = 0; i < 4; i++) {
        if (SDL_abs(pixel[i] - (int)(want[i] * 255 + 0.5f)) > 2) {
            return 0;
        }
    }
    return 1;
}

static int language(void)
{
    static const GLfloat numbers[4] = { 0.1f, 0.2f, 0.3f, 0.4f }, m3[9] = { 1, 2, 3, 4, 5, 6, 7, 8, 10 };
    static char text[2048];
    GLuint picture = texture(GL_TEXTURE_2D, GL_CLAMP_TO_EDGE, GL_NEAREST), target;
    GLubyte pixel[4];
    int ok = 1, i;
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, 16, 16, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
    glGenFramebuffers(1, &target);
    glBindFramebuffer(GL_FRAMEBUFFER, target);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, picture, 0);
    ok &= check(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE, "GLES2 target");
    glViewport(0, 0, 16, 16);
    for (i = 0; i < (int)SDL_arraysize(LANGUAGE); i++) {
        GLuint name;
        snprintf(text, sizeof(text), "%s\nprecision highp float; varying vec2 v;\n"
                 "uniform float one, numbers[4]; uniform mat3 m3; uniform int two;\n%s\n"
                 "void main() { vec4 r = vec4(0.0); %s gl_FragColor = r; }",
                 LANGUAGE[i].before[0] == '#' ? LANGUAGE[i].before : "",
                 LANGUAGE[i].before[0] == '#' ? "" : LANGUAGE[i].before, LANGUAGE[i].code);
        name = program(WHOLE, text);
        if (!check(name != 0, LANGUAGE[i].code)) {
            ok = 0;
            continue;
        }
        use(name);
        glUniform1f(at("one"), 1);
        glUniform1i(at("two"), 2);
        glUniform1fv(at("numbers"), 4, numbers);
        glUniformMatrix3fv(at("m3"), 1, GL_FALSE, m3);
        draw_whole();
        glReadPixels(9, 5, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);
        ok &= check(close_to(pixel, LANGUAGE[i].want), LANGUAGE[i].code);
        glDeleteProgram(name);
    }
    for (i = 0; i < (int)SDL_arraysize(MISTAKES); i++) {
        snprintf(text, sizeof(text), "%s%s", MISTAKES[i][0] ? "precision highp float; " : "", MISTAKES[i]);
        ok &= check(shader(GL_FRAGMENT_SHADER, text, 1) == 0, MISTAKES[i]);
    }
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    glDeleteFramebuffers(1, &target);
    glDeleteTextures(1, &picture);
    return ok & check(glGetError() == GL_NO_ERROR, "GLES2 errors");
}

/* Mixing, a stencil, cutting, points, and a copy of the picture, 64x64. */
static int states(void)
{
    static const GLfloat dot[2] = { 0, 0 }, left[8] = { -1, -1, 0, -1, -1, 1, 0, 1 };
    GLuint name = program("attribute vec2 place; void main() { gl_PointSize = 16.0; gl_Position = vec4(place, 0.0, 1.0); }",
                          FLOATS "uniform vec4 color; uniform float round; void main() {\n"
                          "    if (round > 0.5 && length(gl_PointCoord - 0.5) > 0.5) discard; gl_FragColor = color; }");
    GLuint copy, show = program(WHOLE, FLOATS "varying vec2 v; uniform sampler2D s; void main() { gl_FragColor = texture2D(s, v); }");
    GLubyte all[64 * 64 * 4];
    int ok = check(name && show, "GLES2 programs");
    #define AT(x, y) (all[((y) * 64 + (x)) * 4] << 16 | all[((y) * 64 + (x)) * 4 + 1] << 8 | all[((y) * 64 + (x)) * 4 + 2])
    #define READ() glReadPixels(0, 0, 64, 64, GL_RGBA, GL_UNSIGNED_BYTE, all)
    if (!ok) {
        return 0;
    }
    glViewport(0, 0, 64, 64);
    glClearColor(0, 0, 1, 1);
    glClearStencil(0);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
    use(name);
    glEnableVertexAttribArray(0);
    glEnable(GL_STENCIL_TEST);
    glStencilFunc(GL_ALWAYS, 1, 255);
    glStencilOp(GL_KEEP, GL_KEEP, GL_REPLACE);
    glUniform4f(at("color"), 1, 0, 0, 1);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, left);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    glStencilFunc(GL_EQUAL, 0, 255);
    glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);
    glEnable(GL_BLEND);
    glBlendFunc(GL_SRC_ALPHA, GL_ONE);
    glUniform4f(at("color"), 0, 1, 0, 0.6f);
    draw_whole();
    glDisable(GL_STENCIL_TEST);
    glDisable(GL_BLEND);
    glEnable(GL_SCISSOR_TEST);
    glScissor(0, 0, 8, 8);
    glClearColor(1, 1, 1, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    glDisable(GL_SCISSOR_TEST);
    glUniform4f(at("color"), 1, 1, 0, 1);
    glUniform1f(at("round"), 1);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, dot);
    glDrawArrays(GL_POINTS, 0, 1);
    READ();
    ok &= check(AT(20, 60) == 0xFF0000 && AT(31, 5) == 0xFF0000, "GLES2 stencil");
    ok &= check(AT(50, 60) == 0x0099FF && AT(32, 5) == 0x0099FF, "GLES2 mixing");
    ok &= check(AT(7, 7) == 0xFFFFFF && AT(8, 7) == 0xFF0000 && AT(7, 8) == 0xFF0000, "GLES2 scissor");
    ok &= check(AT(32, 32) == 0xFFFF00 && AT(25, 32) == 0xFFFF00 && AT(25, 25) == 0xFF0000, "GLES2 round point");

    /* The upper half of a copy, turned over. */
    copy = texture(GL_TEXTURE_2D, GL_CLAMP_TO_EDGE, GL_NEAREST);
    glCopyTexImage2D(GL_TEXTURE_2D, 0, GL_RGB, 0, 0, 64, 64, 0);
    use(show);
    glViewport(0, 32, 64, 32);
    draw_whole();
    READ();
    ok &= check(AT(3, 33) == 0xFFFFFF && AT(3, 36) == 0xFF0000 && AT(60, 62) == 0x0099FF && AT(32, 48) == 0xFFFF00,
                "GLES2 copy of the picture");
    glDeleteTextures(1, &copy);
    glDeleteProgram(name);
    glDeleteProgram(show);
    #undef AT
    #undef READ
    return ok & check(glGetError() == GL_NO_ERROR, "GLES2 errors");
}

/* Without a window, in the memory of the program. */
static int selftest(void)
{
    static uint32_t memory[96 * 64];
    int ok, i;
    setenv("LIBGL_ALWAYS_SOFTWARE", "1", 1);
    delta_gl2_set_framebuffer(memory, 96, 64);
    printf("GLES2: %s\n", (const char *)glGetString(GL_RENDERER));
    ok = language() & states();
    /* A little of each picture: it must not be of one color. */
    for (i = 0; i < SCENE_COUNT; i++) {
        int k, different = 0;
        glViewport(0, 0, 96, 64);
        SCENES[i].draw(1.5f);
        glFinish();
        for (k = 1; k < 96 * 64; k++) {
            different += memory[k] != memory[k - 1];
        }
        ok &= check(different > 300 && glGetError() == GL_NO_ERROR, SCENES[i].name);
        if (i == 1) {
            glDeleteTextures(1, &made.depth);
            glDeleteFramebuffers(1, &made.depth_target);
            glDeleteProgram(made.shadow);
            glDeleteProgram(made.lit);
            made.shadow = made.lit = 0;
        }
    }
    delta_gl2_reset();
    forget();
    if (ok) {
        printf("GLES2 OK\n");
    }
    return ok ? 0 : 1;
}

/* ---------- The window ---------- */

static SDL_Window *open_window(SDL_GLContext *context)
{
    SDL_Window *window;
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_ES);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 2);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0);
    window = SDL_CreateWindow("Shaders", SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED, WIDTH, HEIGHT, SDL_WINDOW_OPENGL);
    *context = window ? SDL_GL_CreateContext(window) : NULL;
    if (!*context) {
        printf("Shaders: %s\n", SDL_GetError());
        SDL_DestroyWindow(window);
        return NULL;
    }
    return window;
}

static int draw_all(Uint8 *out, const char *who)
{
    SDL_GLContext context;
    SDL_Window *window = open_window(&context);
    int ok, i;
    if (!window) {
        return 0;
    }
    forget();
    printf("SDL GLES2 %s: %s\n", who, (const char *)glGetString(GL_RENDERER));
    ok = check(SDL_GL_GetProcAddress("glUseProgram") != NULL && !SDL_GL_GetProcAddress("glLoadIdentity"), "GLES2 functions by name");
    ok &= language() & states();
    for (i = 0; i < SCENE_COUNT; i++) {
        glViewport(0, 0, WIDTH, HEIGHT);
        SCENES[i].draw(1.5f);
        glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, out + i * WIDTH * HEIGHT * 4);
        SDL_GL_SwapWindow(window);
        ok &= check(glGetError() == GL_NO_ERROR, SCENES[i].name);
    }
    SDL_GL_DeleteContext(context);
    SDL_DestroyWindow(window);
    return ok;
}

/* SDL_Renderer with the shaders of SDL, also into a texture. */
static int renderer(void)
{
    SDL_Window *window = SDL_CreateWindow("Shaders", SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED, WIDTH, HEIGHT, 0);
    SDL_Renderer *r;
    SDL_RendererInfo info;
    SDL_Texture *t;
    const SDL_Rect small = { 10, 10, 20, 20 }, large = { 100, 50, 64, 64 };
    Uint32 pixel[2] = { 0, 0 };
    int ok = 1;
    SDL_SetHint(SDL_HINT_RENDER_DRIVER, "opengles2");
    r = SDL_CreateRenderer(window, -1, 0);
    if (!check(r && SDL_GetRendererInfo(r, &info) == 0 && strcmp(info.name, "opengles2") == 0, "SDL_Renderer opengles2")) {
        printf("%s\n", SDL_GetError());
        SDL_DestroyWindow(window);
        return 0;
    }
    t = SDL_CreateTexture(r, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_TARGET, 64, 64);
    ok &= check(SDL_SetRenderTarget(r, t) == 0, "SDL_SetRenderTarget");
    SDL_SetRenderDrawColor(r, 0, 0, 255, 255);
    SDL_RenderClear(r);
    SDL_SetRenderDrawColor(r, 255, 200, 0, 255);
    SDL_RenderFillRect(r, &small);
    SDL_SetRenderTarget(r, NULL);
    SDL_SetRenderDrawColor(r, 10, 20, 30, 255);
    SDL_RenderClear(r);
    SDL_RenderCopy(r, t, NULL, &large);
    SDL_RenderReadPixels(r, &(const SDL_Rect){ 115, 65, 1, 1 }, SDL_PIXELFORMAT_ARGB8888, &pixel[0], 4);
    SDL_RenderReadPixels(r, &(const SDL_Rect){ 115, 105, 1, 1 }, SDL_PIXELFORMAT_ARGB8888, &pixel[1], 4);
    ok &= check((pixel[0] & 0xFFFFFF) == 0xFFC800 && (pixel[1] & 0xFFFFFF) == 0x0000FF, "SDL_Renderer picture");
    SDL_RenderPresent(r);
    SDL_DestroyRenderer(r);
    SDL_DestroyWindow(window);
    SDL_SetHint(SDL_HINT_RENDER_DRIVER, "");
    return ok;
}

/* Until the window is closed, or for some seconds. */
static int show(int seconds)
{
    SDL_GLContext context;
    SDL_Window *window = open_window(&context);
    const Uint32 start = SDL_GetTicks();
    Uint32 since = start;
    int scene = 0, frames = 0, all = 0, open = 1;
    if (!window) {
        return 1;
    }
    forget();
    SDL_GL_SetSwapInterval(1);
    printf("Shaders: %s\n", (const char *)glGetString(GL_RENDERER));
    while (open) {
        SDL_Event event;
        const Uint32 time = SDL_GetTicks();
        int w, h, step = 0;
        while (SDL_PollEvent(&event)) {
            if (event.type == SDL_QUIT || (event.type == SDL_WINDOWEVENT && event.window.event == SDL_WINDOWEVENT_CLOSE)) {
                open = 0;
            } else if (event.type == SDL_MOUSEBUTTONDOWN) {
                step = 1;
            } else if (event.type == SDL_KEYDOWN) {
                const SDL_Keycode key = event.key.keysym.sym;
                step = key == SDLK_RIGHT || key == SDLK_SPACE ? 1 : key == SDLK_LEFT ? SCENE_COUNT - 1 : 0;
                open = open && key != SDLK_ESCAPE;
            }
        }
        if (seconds) {
            open = open && time - start < (Uint32)seconds * 1000;
            step = (int)((time - start) * (Uint32)SCENE_COUNT / ((Uint32)seconds * 1000 + 1)) - scene;
        }
        if (step || time - since >= 2000) {
            printf("Shaders: %s, %u pictures per second\n", SCENES[scene].name,
                   (unsigned)((Uint32)frames * 1000 / SDL_max(time - since, 1)));
            fflush(stdout);
            since = time;
            frames = 0;
            scene = (scene + step) % SCENE_COUNT;
        }
        SDL_GetWindowSize(window, &w, &h);
        glViewport(0, 0, w, h);
        SCENES[scene].draw((float)(time - start) / 1000.0f);
        SDL_GL_SwapWindow(window);
        frames++;
        all++;
    }
    all = check(all > 0 && glGetError() == GL_NO_ERROR, "GLES2 window");
    SDL_GL_DeleteContext(context);
    SDL_DestroyWindow(window);
    return all ? 0 : 1;
}

static int opengl(int seconds)
{
    const size_t size = (size_t)WIDTH * HEIGHT * 4;
    Uint8 *first = SDL_calloc(SCENE_COUNT, size), *second = SDL_calloc(SCENE_COUNT, size);
    int ok, i;
    if (!first || !second) {
        return 1;
    }
    ok = draw_all(first, "as it is");
    ok &= renderer();
    setenv("LIBGL_ALWAYS_SOFTWARE", "1", 1);
    ok &= draw_all(second, "by the processor");
    ok &= renderer();
    unsetenv("LIBGL_ALWAYS_SOFTWARE");
    for (i = 0; i < SCENE_COUNT; i++) {
        const Uint8 *a = first + (size_t)i * size, *b = second + (size_t)i * size;
        size_t k, far = 0;
        for (k = 0; k < size; k++) {
            far += SDL_abs(a[k] - b[k]) > 24;
        }
        printf("SDL GLES2 %s: %u of 1000 differ\n", SCENES[i].name, (unsigned)(far * 1000 / size));
        ok &= check(far * 100 < size * 2, SCENES[i].name);
    }
    SDL_free(first);
    SDL_free(second);
    ok &= show(seconds) == 0;
    if (ok) {
        printf("SDL GLES2 OK\n");
    }
    return ok ? 0 : 1;
}

int main(int argc, char **argv)
{
    int result;
    if (argc > 1 && strcmp(argv[1], "--selftest") == 0) {
        return selftest();
    }
    if (SDL_Init(SDL_INIT_VIDEO) < 0) {
        printf("Shaders: %s\n", SDL_GetError());
        return 1;
    }
    if (argc > 1 && strcmp(argv[1], "--opengl") == 0) {
        result = opengl(argc > 2 ? atoi(argv[2]) : 5);
    } else {
        result = show(0);
    }
    SDL_Quit();
    return result;
}
