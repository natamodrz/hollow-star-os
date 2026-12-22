/* Extensions of OpenGL ES 2.0 for Hollow Star OS (LGPL-2.1-or-later). */
#ifndef _DELTA_GLES2_GL2EXT_H
#define _DELTA_GLES2_GL2EXT_H

#include <GLES2/gl2.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Those that glGetString(GL_EXTENSIONS) names. */
#define GL_BGRA_EXT                          0x80E1
#define GL_BGRA8_EXT                         0x93A1
#define GL_MIN_EXT                           0x8007
#define GL_MAX_EXT                           0x8008
#define GL_RGB8_OES                          0x8051
#define GL_RGBA8_OES                         0x8058
#define GL_DEPTH_COMPONENT24_OES             0x81A6
#define GL_DEPTH_COMPONENT32_OES             0x81A7
#define GL_DEPTH_STENCIL_OES                 0x84F9
#define GL_UNSIGNED_INT_24_8_OES             0x84FA
#define GL_DEPTH24_STENCIL8_OES              0x88F0
#define GL_FRAGMENT_SHADER_DERIVATIVE_HINT_OES 0x8B8B
#define GL_VERTEX_ARRAY_BINDING_OES          0x85B5

void glBindVertexArrayOES(GLuint array);
void glDeleteVertexArraysOES(GLsizei n, const GLuint *arrays);
void glGenVertexArraysOES(GLsizei n, GLuint *arrays);
GLboolean glIsVertexArrayOES(GLuint array);

#ifdef __cplusplus
}
#endif

#endif
