/* Runs the code of shaders on the processor, 16 corners or pixels at once (LGPL-2.1-or-later). */
#ifndef DELTA_SHADE_H
#define DELTA_SHADE_H

#include "glsl.h"

/* 16 numbers. A block of pixels has 4 rows of 4. */
#define LANES 16
typedef float V __attribute__((vector_size(64), aligned(16)));
typedef int32_t VI __attribute__((vector_size(64), aligned(16)));

typedef struct Shader Shader;
typedef struct Lanes Lanes;

/* Reads a texture. `kind`: 0 with the level from the neighbours, 1 that and `level` more, 2 `level`.
 * Only the lanes in `lanes` matter. */
typedef void Sampler(void *user, int sampler, int kind, const V at[3], const V *level, uint32_t lanes,
                     V out[4]);

/* The code made ready, for all threads. */
Shader *shade_make(const Glsl *code);
void shade_free(Shader *shader);

/* Memory for one thread: all temporaries, constants, uniforms and inputs. */
Lanes *shade_lanes(const Shader *shader);
void shade_uniforms(Lanes *lanes, const float *values);
V *shade_inputs(Lanes *lanes);
V *shade_temps(Lanes *lanes);
/* Runs it for the lanes with bits in `lanes`. Returns those that did not discard. `down`: 1 if the next
 * row of lanes is lower on the picture as OpenGL counts, so that dFdy is turned round. */
uint32_t shade_run(Lanes *lanes, uint32_t active, int down, Sampler *sampler, void *user);
void shade_lanes_free(Lanes *lanes);

#endif
