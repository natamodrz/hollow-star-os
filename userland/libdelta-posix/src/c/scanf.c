/* sscanf and vsscanf (libdelta-posix, LGPL-2.1-or-later): integers (%d %i %u %o %x %X %p), floating
 * point (%f %e %g %a, with l and L), strings (%s %c %[...]), %n and %%, with field widths, the
 * assignment suppression `*` and the size letters hh h l ll j z t L. */
#include <ctype.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum size { SIZE_HH, SIZE_H, SIZE_INT, SIZE_L, SIZE_LL, SIZE_J, SIZE_Z, SIZE_T, SIZE_LD };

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

/* Copies at most `width` characters of `text` (0 = no limit) for strto* to read. */
static const char *field(const char *text, int width, char *buffer, size_t size)
{
    size_t n;
    if (width <= 0) {
        return text;
    }
    n = (size_t)width < size - 1 ? (size_t)width : size - 1;
    memcpy(buffer, text, n);
    buffer[n] = '\0';
    return buffer;
}

int vsscanf(const char *text, const char *format, va_list arguments)
{
    const char *start = text;
    int assigned = 0, any_input = 0;
    va_list args;
    va_copy(args, arguments);

    while (*format) {
        int suppress = 0, width = 0;
        enum size size = SIZE_INT;
        char buffer[128];

        if (isspace((unsigned char)*format)) {
            while (isspace((unsigned char)*format)) format++;
            while (isspace((unsigned char)*text)) text++;
            continue;
        }
        if (*format != '%' || format[1] == '%') {
            if (*format == '%') format++;
            if (*text != *format) break;
            text++;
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
        const char conversion = *format++;
        if (conversion == '\0') break;
        if (conversion == 'n') {
            if (!suppress) store_integer(&args, size, (unsigned long long)(text - start));
            continue;
        }
        if (conversion != 'c' && conversion != '[') {
            while (isspace((unsigned char)*text)) text++;
        }
        if (*text == '\0') {
            va_end(args);
            return any_input || assigned ? assigned : EOF;
        }

        switch (conversion) {
        case 'd': case 'i': case 'u': case 'o': case 'x': case 'X': case 'p': {
            int base = conversion == 'd' || conversion == 'u' ? 10
                     : conversion == 'o' ? 8
                     : conversion == 'i' ? 0 : 16;
            const char *from = field(text, width, buffer, sizeof buffer);
            char *end;
            unsigned long long value = conversion == 'd' || conversion == 'i'
                ? (unsigned long long)strtoll(from, &end, base)
                : strtoull(from, &end, base);
            if (end == from) goto done;
            text += end - from;
            any_input = 1;
            if (!suppress) {
                if (conversion == 'p') *va_arg(args, void **) = (void *)(uintptr_t)value;
                else store_integer(&args, size, value);
                assigned++;
            }
            break;
        }
        case 'f': case 'F': case 'e': case 'E': case 'g': case 'G': case 'a': case 'A': {
            const char *from = field(text, width, buffer, sizeof buffer);
            char *end;
            double value = strtod(from, &end);
            if (end == from) goto done;
            text += end - from;
            any_input = 1;
            if (!suppress) {
                if (size == SIZE_LD) *va_arg(args, long double *) = (long double)value;
                else if (size == SIZE_L) *va_arg(args, double *) = value;
                else *va_arg(args, float *) = (float)value;
                assigned++;
            }
            break;
        }
        case 's': {
            char *out = suppress ? NULL : va_arg(args, char *);
            int n = 0;
            while (*text && !isspace((unsigned char)*text) && (width == 0 || n < width)) {
                if (out) out[n] = *text;
                n++;
                text++;
            }
            if (out) {
                out[n] = '\0';
                assigned++;
            }
            any_input = 1;
            break;
        }
        case 'c': {
            char *out = suppress ? NULL : va_arg(args, char *);
            int n = width ? width : 1, i;
            for (i = 0; i < n; i++) {
                if (!*text) goto done;
                if (out) out[i] = *text;
                text++;
            }
            if (out) assigned++;
            any_input = 1;
            break;
        }
        case '[': {
            char *out = suppress ? NULL : va_arg(args, char *);
            int negate = 0, n = 0;
            const char *set;
            if (*format == '^') {
                negate = 1;
                format++;
            }
            set = format;
            if (*format == ']') format++;
            while (*format && *format != ']') format++;
            size_t set_len = (size_t)(format - set);
            if (*format == ']') format++;
            while (*text && (width == 0 || n < width)) {
                int in_set = 0;
                size_t i;
                for (i = 0; i < set_len; i++) {
                    if (i + 2 < set_len && set[i + 1] == '-') {
                        if ((unsigned char)*text >= (unsigned char)set[i] &&
                            (unsigned char)*text <= (unsigned char)set[i + 2]) in_set = 1;
                        i += 2;
                    } else if (set[i] == *text) {
                        in_set = 1;
                    }
                }
                if (in_set == negate) break;
                if (out) out[n] = *text;
                n++;
                text++;
            }
            if (n == 0) goto done;
            if (out) {
                out[n] = '\0';
                assigned++;
            }
            any_input = 1;
            break;
        }
        default:
            goto done;
        }
    }
done:
    va_end(args);
    return assigned;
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
