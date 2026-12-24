/* scanf and its relatives (libdelta-posix, LGPL-2.1-or-later): integers (%d %i %u %o %x %X %p),
 * floating point (%f %e %g %a, with l and L), strings (%s %c %[...]), %n and %%, with field widths,
 * the assignment suppression `*` and the size letters hh h l ll j z t L. */
#include <ctype.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum size { SIZE_HH, SIZE_H, SIZE_INT, SIZE_L, SIZE_LL, SIZE_J, SIZE_Z, SIZE_T, SIZE_LD };

/* Where the characters come from: a string, or a file, of which only the next one is known. */
struct source {
    const char *text;
    FILE *file;
    int next;
    unsigned long long read;
};

static int fetch(struct source *in)
{
    if (in->file) {
        return in->file == stdin ? getchar() : fgetc(in->file);
    }
    return *in->text ? (unsigned char)*in->text++ : EOF;
}

static void advance(struct source *in)
{
    in->read++;
    in->next = fetch(in);
}

static void skip_spaces(struct source *in)
{
    while (in->next != EOF && isspace(in->next)) {
        advance(in);
    }
}

static void store_integer(va_list *args, enum size size, unsigned long long value)
{
    switch (size) {
    case SIZE_HH: *va_arg(*args, signed char *) = (signed char)value; break;
    case SIZE_H: *va_arg(*args, short *) = (short)value; break;
    case SIZE_L: *va_arg(*args, long *) = (long)value; break;
    case SIZE_LL: *va_arg(*args, long long *) = (long long)value; break;
    case SIZE_J: *va_arg(*args, intmax_t *) = (intmax_t)value; break;
    case SIZE_Z: *va_arg(*args, size_t *) = (size_t)value; break;
    case SIZE_T: *va_arg(*args, ptrdiff_t *) = (ptrdiff_t)value; break;
    default: *va_arg(*args, int *) = (int)value; break;
    }
}

/* The text of a number, as far as it may belong to one. */
struct number {
    char text[128];
    int len, most;
};

/* Takes the next character if it is one of `wanted`. */
static int take(struct source *in, struct number *number, const char *wanted)
{
    if (number->len >= number->most || in->next == EOF || in->next == 0 ||
        !strchr(wanted, in->next)) {
        return 0;
    }
    number->text[number->len++] = (char)in->next;
    advance(in);
    return 1;
}

static const char DECIMAL[] = "0123456789", HEX[] = "0123456789abcdefABCDEF";

/* Reads an integer to `base` (0 = as its beginning says) and returns the base. */
static int take_integer(struct source *in, struct number *number, int base)
{
    const char *digits;
    take(in, number, "+-");
    if ((base == 0 || base == 16) && take(in, number, "0")) {
        if (take(in, number, "xX")) {
            base = 16;
        } else if (base == 0) {
            base = 8;
        }
    }
    if (base == 0) {
        base = 10;
    }
    digits = base == 16 ? HEX : base == 8 ? "01234567" : DECIMAL;
    while (take(in, number, digits)) {
    }
    return base;
}

static void take_float(struct source *in, struct number *number)
{
    const char *digits = DECIMAL, *exponent = "eE";
    take(in, number, "+-");
    if (in->next != EOF && isalpha(in->next)) {
        /* inf, infinity, nan */
        while (take(in, number, "infatyINFATY")) {
        }
        return;
    }
    if (take(in, number, "0") && take(in, number, "xX")) {
        digits = HEX;
        exponent = "pP";
    }
    while (take(in, number, digits)) {
    }
    if (take(in, number, ".")) {
        while (take(in, number, digits)) {
        }
    }
    if (number->len > 0 && take(in, number, exponent)) {
        take(in, number, "+-");
        while (take(in, number, DECIMAL)) {
        }
    }
}

/* Whether `c` is in the `len` characters of a set such as `a-z_`. */
static int in_set(int c, const char *set, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        if (i + 2 < len && set[i + 1] == '-') {
            if (c >= (unsigned char)set[i] && c <= (unsigned char)set[i + 2]) {
                return 1;
            }
            i += 2;
        } else if ((unsigned char)set[i] == c) {
            return 1;
        }
    }
    return 0;
}

static int scan(struct source *in, const char *format, va_list *args)
{
    int assigned = 0;

    while (*format) {
        int suppress = 0, width = 0;
        enum size size = SIZE_INT;
        struct number number;
        char conversion;

        if (isspace((unsigned char)*format)) {
            format++;
            skip_spaces(in);
            continue;
        }
        if (*format != '%' || format[1] == '%') {
            if (*format == '%') {
                format++;
                skip_spaces(in);
            }
            if (in->next == EOF) goto end_of_input;
            if (in->next != (unsigned char)*format) return assigned;
            advance(in);
            format++;
            continue;
        }
        format++;
        if (*format == '*') {
            suppress = 1;
            format++;
        }
        while (isdigit((unsigned char)*format)) width = width * 10 + (*format++ - '0');
        switch (*format) {
        case 'h': size = format[1] == 'h' ? (format++, SIZE_HH) : SIZE_H; format++; break;
        case 'l': size = format[1] == 'l' ? (format++, SIZE_LL) : SIZE_L; format++; break;
        case 'L': size = SIZE_LD; format++; break;
        case 'j': size = SIZE_J; format++; break;
        case 'z': size = SIZE_Z; format++; break;
        case 't': size = SIZE_T; format++; break;
        default: break;
        }
        conversion = *format;
        if (conversion == '\0') return assigned;
        format++;
        if (conversion == 'n') {
            if (!suppress) store_integer(args, size, in->read);
            continue;
        }
        if (conversion != 'c' && conversion != '[') skip_spaces(in);
        if (in->next == EOF) goto end_of_input;

        number.len = 0;
        number.most = (int)sizeof number.text - 1;
        if (width > 0 && width < number.most) number.most = width;

        switch (conversion) {
        case 'd': case 'i': case 'u': case 'o': case 'x': case 'X': case 'p': {
            int base = conversion == 'd' || conversion == 'u' ? 10
                     : conversion == 'o' ? 8
                     : conversion == 'i' ? 0 : 16;
            unsigned long long value;
            char *end;
            base = take_integer(in, &number, base);
            number.text[number.len] = '\0';
            value = conversion == 'd' || conversion == 'i'
                ? (unsigned long long)strtoll(number.text, &end, base)
                : strtoull(number.text, &end, base);
            if (end == number.text) return assigned;
            if (!suppress) {
                if (conversion == 'p') *va_arg(*args, void **) = (void *)(uintptr_t)value;
                else store_integer(args, size, value);
                assigned++;
            }
            break;
        }
        case 'f': case 'F': case 'e': case 'E': case 'g': case 'G': case 'a': case 'A': {
            double value;
            char *end;
            take_float(in, &number);
            number.text[number.len] = '\0';
            value = strtod(number.text, &end);
            if (end == number.text) return assigned;
            if (!suppress) {
                if (size == SIZE_LD) *va_arg(*args, long double *) = (long double)value;
                else if (size == SIZE_L) *va_arg(*args, double *) = value;
                else *va_arg(*args, float *) = (float)value;
                assigned++;
            }
            break;
        }
        case 's': case 'c': case '[': {
            char *out = suppress ? NULL : va_arg(*args, char *);
            const char *set = format;
            size_t set_len = 0;
            int negate = 0, n = 0;
            if (conversion == 'c' && width == 0) width = 1;
            if (conversion == '[') {
                if (*format == '^') {
                    negate = 1;
                    format++;
                }
                set = format;
                if (*format == ']') format++;
                while (*format && *format != ']') format++;
                set_len = (size_t)(format - set);
                if (*format == ']') format++;
            }
            while (in->next != EOF && (width == 0 || n < width)) {
                if (conversion == 's' && isspace(in->next)) break;
                if (conversion == '[' && in_set(in->next, set, set_len) == negate) break;
                if (out) out[n] = (char)in->next;
                n++;
                advance(in);
            }
            if (n == 0) return assigned;
            if (out) {
                if (conversion != 'c') out[n] = '\0';
                assigned++;
            }
            break;
        }
        default:
            return assigned;
        }
    }
    return assigned;

end_of_input:
    /* As other systems do, also after conversions that were not stored. */
    return assigned ? assigned : EOF;
}

int vsscanf(const char *text, const char *format, va_list arguments)
{
    struct source in = {text, NULL, EOF, 0};
    va_list args;
    int result;
    in.next = fetch(&in);
    va_copy(args, arguments);
    result = scan(&in, format, &args);
    va_end(args);
    return result;
}

int vfscanf(FILE *file, const char *format, va_list arguments)
{
    struct source in = {NULL, file, EOF, 0};
    va_list args;
    int result;
    in.next = fetch(&in);
    va_copy(args, arguments);
    result = scan(&in, format, &args);
    va_end(args);
    /* The character that did not fit is for the next reader. */
    if (in.next != EOF) {
        ungetc(in.next, file);
    }
    return result;
}

int vscanf(const char *format, va_list args)
{
    return vfscanf(stdin, format, args);
}

int sscanf(const char *text, const char *format, ...)
{
    va_list args;
    int result;
    va_start(args, format);
    result = vsscanf(text, format, args);
    va_end(args);
    return result;
}

int fscanf(FILE *file, const char *format, ...)
{
    va_list args;
    int result;
    va_start(args, format);
    result = vfscanf(file, format, args);
    va_end(args);
    return result;
}

int scanf(const char *format, ...)
{
    va_list args;
    int result;
    va_start(args, format);
    result = vfscanf(stdin, format, args);
    va_end(args);
    return result;
}
