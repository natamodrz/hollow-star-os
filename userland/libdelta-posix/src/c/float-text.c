/* Floating point numbers as text, for printf. A double is a whole number times a power of two, so
 * it has an end in decimal too: all its digits are worked out, and then rounded once. */
#include "float-text.h"

#include <stdint.h>
#include <string.h>

#define BILLION 1000000000u
/* 2^1024 has 309 digits before the point, 2^-1074 has 1074 after it: 9 digits in each part. */
#define WHOLE 35
#define PARTS (WHOLE + 121)

struct decimal {
    /* Digits without zeros in front, as numbers, and how many are before the point (may be
     * negative, for 0.001 and smaller). */
    unsigned char digits[PARTS * 9];
    int count, point;
};

static void to_decimal(struct decimal *d, uint64_t number, int power) {
    /* Parts of nine digits; the point is after part WHOLE - 1. */
    uint32_t parts[PARTS] = {0};
    int first = WHOLE - 3, end = WHOLE;
    parts[WHOLE - 1] = (uint32_t)(number % BILLION);
    parts[WHOLE - 2] = (uint32_t)(number / BILLION % BILLION);
    parts[WHOLE - 3] = (uint32_t)(number / BILLION / BILLION);
    while (power > 0) {
        int step = power < 29 ? power : 29;
        uint64_t carry = 0;
        for (int i = WHOLE - 1; i >= first; i--) {
            carry += (uint64_t)parts[i] << step;
            parts[i] = (uint32_t)(carry % BILLION);
            carry /= BILLION;
        }
        if (carry) parts[--first] = (uint32_t)carry;
        power -= step;
    }
    while (power < 0) {
        /* A billion can be halved nine times, so what is left fits in one more part. */
        int step = power > -9 ? -power : 9;
        uint32_t rest = 0, mask = (1u << step) - 1;
        for (int i = first; i < end; i++) {
            uint32_t part = parts[i];
            parts[i] = (part >> step) + rest * (BILLION >> step);
            rest = part & mask;
        }
        if (rest) parts[end++] = rest * (BILLION >> step);
        while (first < end && !parts[first]) first++;
        power += step;
    }
    d->count = 0;
    d->point = (WHOLE - first) * 9;
    for (int i = first; i < end; i++) {
        uint32_t part = parts[i];
        for (int k = 8; k >= 0; k--, part /= 10) d->digits[d->count + k] = (unsigned char)(part % 10);
        d->count += 9;
    }
    int zeros = 0;
    while (zeros < d->count && !d->digits[zeros]) zeros++;
    memmove(d->digits, d->digits + zeros, (size_t)(d->count - zeros));
    d->count -= zeros;
    d->point -= zeros;
    while (d->count && !d->digits[d->count - 1]) d->count--;
    if (!d->count) d->point = 1;
}

/* Keeps `keep` digits, rounded to the nearest, or to the even one in the middle. */
static void round_digits(struct decimal *d, int keep) {
    if (keep >= d->count) return;
    if (keep < 0) {
        d->count = 0;
        return;
    }
    int next = d->digits[keep];
    int up = next > 5 || (next == 5 && (d->count > keep + 1 || (keep && d->digits[keep - 1] % 2)));
    d->count = keep;
    if (up) {
        int i = keep;
        while (i > 0 && d->digits[i - 1] == 9) i--;
        d->count = i;
        if (i) {
            d->digits[i - 1]++;
        } else {
            d->digits[0] = 1;
            d->count = 1;
            d->point++;
        }
    }
    while (d->count && !d->digits[d->count - 1]) d->count--;
}

static char digit(const struct decimal *d, int i) { return (char)('0' + (i >= 0 && i < d->count ? d->digits[i] : 0)); }

/* The exponent, with at least `least` digits. */
static size_t exponent(char *out, char letter, int value, int least) {
    size_t len = 0;
    char digits[6];
    int count = 0;
    out[len++] = letter;
    out[len++] = value < 0 ? '-' : '+';
    if (value < 0) value = -value;
    do digits[count++] = (char)('0' + value % 10);
    while (value /= 10);
    while (count < least) digits[count++] = '0';
    while (count) out[len++] = digits[--count];
    return len;
}

/* Hexadecimal: 1.8p+4. */
static size_t hexadecimal(char *out, uint64_t bits, int capital, int precision, int alternate, size_t *zeros_at,
                          int *zeros) {
    const char *names = capital ? "0123456789ABCDEF" : "0123456789abcdef";
    uint64_t number = bits & ((1ull << 52) - 1);
    int power = (int)(bits >> 52 & 0x7ff);
    if (power) number |= 1ull << 52;
    else power = number ? 1 : 1023;
    power -= 1023;
    int shown = 13;
    if (precision >= 0 && precision < 13) {
        int gone = (13 - precision) * 4;
        uint64_t half = 1ull << (gone - 1), rest = number & ((half << 1) - 1);
        number >>= gone;
        if (rest > half || (rest == half && (number & 1))) number++;
        number <<= gone;
        shown = precision;
    } else if (precision < 0) {
        while (shown && !(number >> (13 - shown) * 4 & 15)) shown--;
    }
    size_t len = 0;
    out[len++] = names[number >> 52];
    if (shown || precision > 0 || alternate) out[len++] = '.';
    for (int i = 0; i < shown; i++) out[len++] = names[number >> (12 - i) * 4 & 15];
    *zeros_at = len;
    *zeros = precision > 13 ? precision - 13 : 0;
    return len + exponent(out + len, capital ? 'P' : 'p', power, 1);
}

size_t __delta_float_text(char *out, double value, char style, int precision, int alternate, size_t *zeros_at,
                          int *zeros) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    int capital = style < 'a', power = (int)(bits >> 52 & 0x7ff);
    uint64_t number = bits & ((1ull << 52) - 1);
    style |= 32;
    *zeros = 0;
    *zeros_at = 0;
    if (power == 0x7ff) {
        memcpy(out, number ? (capital ? "NAN" : "nan") : (capital ? "INF" : "inf"), 3);
        return 3;
    }
    if (style == 'a') return hexadecimal(out, bits, capital, precision, alternate, zeros_at, zeros);

    struct decimal d;
    if (power) number |= 1ull << 52;
    else power = 1;
    to_decimal(&d, number, power - 1075);
    if (precision < 0) precision = 6;
    int trim = 0;
    if (style == 'g') {
        /* The shorter one; `precision` counts all digits. */
        if (precision == 0) precision = 1;
        round_digits(&d, precision);
        int e = d.point - 1;
        trim = !alternate;
        if (e < -4 || e >= precision) {
            style = 'e';
            precision--;
        } else {
            style = 'f';
            precision -= d.point;
        }
    }
    size_t len = 0;
    int from;
    if (style == 'e') {
        round_digits(&d, precision + 1);
        out[len++] = digit(&d, 0);
        from = 1;
    } else {
        round_digits(&d, d.point + precision);
        if (d.point <= 0) out[len++] = '0';
        for (int i = 0; i < d.point; i++) out[len++] = digit(&d, i);
        from = d.point;
    }
    if (trim) {
        int used = d.count - from;
        precision = used < 0 ? 0 : used < precision ? used : precision;
    }
    if (precision > 0 || alternate) out[len++] = '.';
    int written = precision < 64 ? precision : 64;
    /* Digits after those are written only when there are any. */
    *zeros = precision - written;
    for (int i = 0; i < written; i++) out[len++] = digit(&d, from + i);
    *zeros_at = len;
    if (style == 'e') len += exponent(out + len, capital ? 'E' : 'e', d.count ? d.point - 1 : 0, 2);
    return len;
}
