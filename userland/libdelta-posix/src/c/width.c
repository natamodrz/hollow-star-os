/* How many columns characters take in a terminal (libdelta-posix, LGPL-2.1-or-later). */
#include <stddef.h>
#include <wchar.h>

struct range {
    unsigned first, last;
};

/* Marks that are drawn over the character before them, and characters without a picture. */
static const struct range none[] = {
    {0x0300, 0x036F}, {0x0483, 0x0489}, {0x0591, 0x05BD}, {0x0610, 0x061A}, {0x064B, 0x065F},
    {0x06D6, 0x06DC}, {0x06DF, 0x06E4}, {0x0E31, 0x0E31}, {0x0E34, 0x0E3A}, {0x0E47, 0x0E4E},
    {0x1AB0, 0x1AFF}, {0x1DC0, 0x1DFF}, {0x200B, 0x200F}, {0x202A, 0x202E}, {0x2060, 0x2064},
    {0x20D0, 0x20F0}, {0x302A, 0x302D}, {0x3099, 0x309A}, {0xFE00, 0xFE0F}, {0xFE20, 0xFE2F},
    {0xFEFF, 0xFEFF}, {0xE0100, 0xE01EF},
};

/* Chinese, Japanese and Korean, and emoji. */
static const struct range wide[] = {
    {0x1100, 0x115F}, {0x231A, 0x231B}, {0x2329, 0x232A}, {0x23E9, 0x23EC}, {0x25FD, 0x25FE},
    {0x2E80, 0x303E}, {0x3041, 0x33FF}, {0x3400, 0x4DBF}, {0x4E00, 0xA4CF}, {0xA960, 0xA97F},
    {0xAC00, 0xD7A3}, {0xF900, 0xFAFF}, {0xFE30, 0xFE6F}, {0xFF00, 0xFF60}, {0xFFE0, 0xFFE6},
    {0x1F300, 0x1F64F}, {0x1F680, 0x1F6FF}, {0x1F900, 0x1F9FF}, {0x20000, 0x3FFFD},
};

static int within(unsigned c, const struct range *ranges, size_t count)
{
    for (size_t i = 0; i < count && ranges[i].first <= c; i++) {
        if (c <= ranges[i].last) {
            return 1;
        }
    }
    return 0;
}

int wcwidth(wchar_t character)
{
    unsigned c = (unsigned)character;
    if (c == 0) {
        return 0;
    }
    if (c < 32 || (c >= 0x7F && c < 0xA0) || c > 0x10FFFF) {
        return -1;
    }
    if (within(c, none, sizeof none / sizeof *none)) {
        return 0;
    }
    return within(c, wide, sizeof wide / sizeof *wide) ? 2 : 1;
}

int wcswidth(const wchar_t *text, size_t count)
{
    int all = 0;
    for (; count > 0 && *text; text++, count--) {
        int width = wcwidth(*text);
        if (width < 0) {
            return -1;
        }
        all += width;
    }
    return all;
}
