/* OpenGL ES 1.1 extension declarations for Hollow Star OS (LGPL-2.1-or-later). */
#ifndef _DELTA_GLES_GLEXT_H
#define _DELTA_GLES_GLEXT_H

#include <GLES/gl.h>

#ifdef __cplusplus
extern "C" {
#endif

/* GL_OES_blend_func_separate */
void glBlendFuncSeparateOES(GLenum src_rgb, GLenum dst_rgb, GLenum src_alpha, GLenum dst_alpha);

/* GL_OES_point_sprite */
#define GL_POINT_SPRITE_OES               0x8861
#define GL_COORD_REPLACE_OES              0x8862

/* Numbers of extensions that this library does not have, for programs that ask for them when they
 * run (glGetString(GL_EXTENSIONS)). */
#define GL_FUNC_ADD_OES                   0x8006
#define GL_MIN_EXT                        0x8007
#define GL_MAX_EXT                        0x8008
#define GL_FUNC_SUBTRACT_OES              0x800A
#define GL_FUNC_REVERSE_SUBTRACT_OES      0x800B
#define GL_FRAMEBUFFER_BINDING_OES        0x8CA6
#define GL_FRAMEBUFFER_COMPLETE_OES       0x8CD5
#define GL_COLOR_ATTACHMENT0_OES          0x8CE0
#define GL_FRAMEBUFFER_OES                0x8D40

#ifdef __cplusplus
}
#endif

#endif
