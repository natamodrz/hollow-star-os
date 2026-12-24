/* Floating point numbers as text: all decimal digits of a double, rounded exactly. */
#ifndef FLOAT_TEXT_H
#define FLOAT_TEXT_H
#include <stddef.h>

/* Enough for %f of the largest double with 64 digits after the point; more are zeros. */
#define FLOAT_TEXT 400

/* Writes `value`, which is not negative, in the `style` f, e, g or a (capitals too), without the
 * sign and "0x". `*zeros` more zeros belong at `*zeros_at`. Returns the length. */
size_t __delta_float_text(char *out, double value, char style, int precision, int alternate, size_t *zeros_at,
                          int *zeros);
#endif
