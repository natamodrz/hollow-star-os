/* Characters of more than one byte (libdelta-posix, LGPL-2.1-or-later). Text is always UTF-8. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>

#define WRONG ((size_t)-1)
#define PART ((size_t)-2)

/* A character may come in pieces. `__count` is the number of bytes that are still missing, with
 * the number of all bytes above it, and `__value` holds the bits of those before. */
size_t mbrtowc(wchar_t *result, const char *text, size_t size, mbstate_t *state)
{
    static mbstate_t own;
    static const unsigned least[] = {0, 0, 0x80, 0x800, 0x10000};
    if (!state) {
        state = &own;
    }
    if (!text) {
        result = 0;
        text = "";
        size = 1;
    }
    unsigned missing = state->__count & 7, all = state->__count >> 3, value = state->__value;
    size_t used = 0;
    if (missing == 0) {
        if (size == 0) {
            return PART;
        }
        unsigned char first = (unsigned char)text[used++];
        if (first < 0x80) {
            if (result) {
                *result = first;
            }
            return first != 0;
        }
        if (first < 0xC2 || first > 0xF4) {
            errno = EILSEQ;
            return WRONG;
        }
        all = first < 0xE0 ? 2 : first < 0xF0 ? 3 : 4;
        value = first & (0x7Fu >> all);
        missing = all - 1;
    }
    for (; missing > 0 && used < size; missing--, used++) {
        unsigned char next = (unsigned char)text[used];
        if ((next & 0xC0) != 0x80) {
            break;
        }
        value = value << 6 | (next & 0x3F);
    }
    if (missing > 0 && used == size) {
        state->__count = missing | all << 3;
        state->__value = value;
        return PART;
    }
    state->__count = state->__value = 0;
    if (missing > 0 || value < least[all] || value > 0x10FFFF || (value >= 0xD800 && value < 0xE000)) {
        errno = EILSEQ;
        return WRONG;
    }
    if (result) {
        *result = (wchar_t)value;
    }
    return used;
}

size_t wcrtomb(char *text, wchar_t character, mbstate_t *state)
{
    unsigned c = (unsigned)character;
    if (state) {
        state->__count = state->__value = 0;
    }
    if (!text) {
        return 1;
    }
    if (c < 0x80) {
        text[0] = (char)c;
        return 1;
    }
    if (c > 0x10FFFF || (c >= 0xD800 && c < 0xE000)) {
        errno = EILSEQ;
        return WRONG;
    }
    size_t size = c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
    for (size_t i = size - 1; i > 0; i--, c >>= 6) {
        text[i] = (char)(0x80 | (c & 0x3F));
    }
    text[0] = (char)((0xF00u >> size & 0xFF) | c);
    return size;
}

int mbsinit(const mbstate_t *state) { return !state || state->__count == 0; }

size_t mbrlen(const char *text, size_t size, mbstate_t *state)
{
    static mbstate_t own;
    return mbrtowc(0, text, size, state ? state : &own);
}

size_t mbsnrtowcs(wchar_t *to, const char **from, size_t size, size_t room, mbstate_t *state)
{
    static mbstate_t own;
    mbstate_t start = {0, 0};
    const char *text = *from;
    size_t count = 0;
    if (!state) {
        state = &own;
    }
    /* Without `to`, only the length is wanted and nothing changes. */
    if (!to) {
        start = *state;
        state = &start;
    }
    while (size > 0 && (!to || count < room)) {
        wchar_t character;
        size_t used = mbrtowc(&character, text, size, state);
        if (used == WRONG) {
            if (to) {
                *from = text;
            }
            return WRONG;
        }
        if (used == PART) {
            text += size;
            break;
        }
        if (to) {
            to[count] = character;
        }
        if (used == 0) {
            if (to) {
                *from = 0;
            }
            return count;
        }
        text += used;
        size -= used;
        count++;
    }
    if (to) {
        *from = text;
    }
    return count;
}

size_t mbsrtowcs(wchar_t *to, const char **from, size_t room, mbstate_t *state)
{
    return mbsnrtowcs(to, from, strlen(*from) + 1, room, state);
}

size_t wcsnrtombs(char *to, const wchar_t **from, size_t size, size_t room, mbstate_t *state)
{
    const wchar_t *text = *from;
    size_t count = 0;
    for (; size > 0; text++, size--) {
        char bytes[MB_CUR_MAX];
        size_t used = wcrtomb(bytes, *text, state);
        if (used == WRONG) {
            if (to) {
                *from = text;
            }
            return WRONG;
        }
        if (to) {
            if (used > room - count) {
                break;
            }
            memcpy(to + count, bytes, used);
        }
        if (*text == 0) {
            if (to) {
                *from = 0;
            }
            return count;
        }
        count += used;
    }
    if (to) {
        *from = text;
    }
    return count;
}

size_t wcsrtombs(char *to, const wchar_t **from, size_t room, mbstate_t *state)
{
    return wcsnrtombs(to, from, (size_t)-1, room, state);
}

size_t mbstowcs(wchar_t *to, const char *from, size_t room)
{
    mbstate_t state = {0, 0};
    return mbsrtowcs(to, &from, room, &state);
}

size_t wcstombs(char *to, const wchar_t *from, size_t room)
{
    return wcsrtombs(to, &from, room, 0);
}

int mbtowc(wchar_t *result, const char *text, size_t size)
{
    mbstate_t state = {0, 0};
    if (!text) {
        return 0;
    }
    size_t used = mbrtowc(result, text, size, &state);
    return used == WRONG || used == PART ? -1 : (int)used;
}

int mblen(const char *text, size_t size) { return mbtowc(0, text, size); }

int wctomb(char *text, wchar_t character)
{
    return text ? (int)wcrtomb(text, character, 0) : 0;
}

wint_t btowc(int c) { return c >= 0 && c <= 127 ? (wint_t)c : WEOF; }
int wctob(wint_t c) { return c <= 127 ? (int)c : -1; }

wint_t fgetwc(FILE *file)
{
    mbstate_t state = {0, 0};
    for (;;) {
        int c = fgetc(file);
        if (c == EOF) {
            if (!mbsinit(&state)) {
                errno = EILSEQ;
            }
            return WEOF;
        }
        char byte = (char)c;
        wchar_t character;
        size_t used = mbrtowc(&character, &byte, 1, &state);
        if (used == WRONG) {
            return WEOF;
        }
        if (used != PART) {
            return (wint_t)character;
        }
    }
}

wint_t getwc(FILE *file) { return fgetwc(file); }

/* As with ungetc(), only one byte is sure to fit. */
wint_t ungetwc(wint_t c, FILE *file)
{
    char bytes[MB_CUR_MAX];
    size_t size = c == WEOF ? WRONG : wcrtomb(bytes, (wchar_t)c, 0);
    if (size == WRONG) {
        return WEOF;
    }
    while (size > 0) {
        if (ungetc((unsigned char)bytes[--size], file) == EOF) {
            return WEOF;
        }
    }
    return c;
}

wint_t fputwc(wchar_t c, FILE *file)
{
    char bytes[MB_CUR_MAX];
    size_t size = wcrtomb(bytes, c, 0);
    return size != WRONG && fwrite(bytes, 1, size, file) == size ? (wint_t)c : WEOF;
}

wint_t putwc(wchar_t c, FILE *file) { return fputwc(c, file); }

/* Latin, Greek and Cyrillic letters have small and big forms at fixed distances. Greek ones with
 * accents are left as they are. */
wint_t __delta_wide_lower(wint_t c)
{
    if ((c >= 0xC0 && c <= 0xDE && c != 0xD7) || (c >= 0x391 && c <= 0x3A9 && c != 0x3A2) ||
        (c >= 0x410 && c <= 0x42F)) {
        return c + 32;
    }
    if (c >= 0x400 && c <= 0x40F) {
        return c + 80;
    }
    if (c == 0x178) {
        return 0xFF;
    }
    if ((c >= 0x139 && c <= 0x148) || (c >= 0x179 && c <= 0x17E)) {
        return c % 2 ? c + 1 : c;
    }
    if ((c >= 0x100 && c <= 0x137 && c != 0x130 && c != 0x131) || (c >= 0x14A && c <= 0x177) ||
        (c >= 0x460 && c <= 0x481) || (c >= 0x48A && c <= 0x4BF) || (c >= 0x1E00 && c <= 0x1E95) ||
        (c >= 0x1EA0 && c <= 0x1EFF)) {
        return c | 1;
    }
    return c;
}

wint_t __delta_wide_upper(wint_t c)
{
    if (c == 0xFF) {
        return 0x178;
    }
    if (c == 0x3C2) {
        return 0x3A3;
    }
    /* A big form is 80, 32 or 1 before its small one. */
    static const unsigned char distances[] = {1, 32, 80};
    for (size_t i = 0; i < sizeof distances; i++) {
        wint_t big = c - distances[i];
        if (c > 0xA0 && big != c && __delta_wide_lower(big) == c) {
            return big;
        }
    }
    return c;
}

int __delta_wide_print(wint_t c)
{
    return wcwidth((wchar_t)c) >= 0 && !(c >= 0xD800 && c < 0xF900) && (c & 0xFFFE) != 0xFFFE &&
           c != 0x2028 && c != 0x2029;
}

int __delta_wide_space(wint_t c)
{
    return c == 0x1680 || (c >= 0x2000 && c <= 0x200A && c != 0x2007) || c == 0x2028 ||
           c == 0x2029 || c == 0x205F || c == 0x3000;
}

/* Signs, arrows, lines and marks are punctuation, everything else that prints is a letter. */
int __delta_wide_alpha(wint_t c)
{
    return __delta_wide_print(c) && !__delta_wide_space(c) && wcwidth((wchar_t)c) > 0 &&
           (c >= 0xC0 || c == 0xAA || c == 0xB5 || c == 0xBA) && c != 0xD7 && c != 0xF7 &&
           !(c >= 0x2000 && c < 0x2C00 && !(c >= 0x2100 && c < 0x2190)) &&
           !(c >= 0x3000 && c < 0x3005) && !(c >= 0x3008 && c < 0x3021) &&
           !(c >= 0xFE10 && c < 0xFE70) && !(c >= 0x1F000 && c < 0x20000);
}
