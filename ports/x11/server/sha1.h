/* SHA-1 with the names of the BSD libc, for glyphs in Xwayland (not for security). */
#ifndef _SHA1_H
#define _SHA1_H
#include <stddef.h>
#include <stdint.h>
typedef struct {
    uint32_t state[5];
    uint64_t length;
    unsigned char block[64];
} SHA1_CTX;
void SHA1Init(SHA1_CTX *context);
void SHA1Update(SHA1_CTX *context, const void *data, size_t size);
void SHA1Final(unsigned char digest[20], SHA1_CTX *context);
#endif
