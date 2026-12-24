/* Dates as text: strftime and strptime. */
#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <time.h>

static const char *const days[7] = {"Sunday",   "Monday", "Tuesday", "Wednesday",
                                    "Thursday", "Friday", "Saturday"};
static const char *const months[12] = {"January", "February", "March",     "April",   "May",      "June",
                                       "July",    "August",   "September", "October", "November", "December"};

void tzset(void) {}

int clock_settime(clockid_t clock, const struct timespec *now) {
    (void)clock;
    (void)now;
    errno = EPERM;
    return -1;
}

/* Hours 1 to 12. */
static int half_day(int hour) { return hour % 12 ? hour % 12 : 12; }

/* Week and year of ISO 8601: weeks begin on Monday, and the first has the first Thursday. */
static int iso_week(const struct tm *tm, int *year) {
    int day = (tm->tm_wday + 6) % 7;
    int week = (tm->tm_yday - day + 10) / 7;
    *year = tm->tm_year + 1900;
    struct tm other = {0};
    if (week < 1) {
        /* The last week of the year before. */
        other.tm_year = tm->tm_year - 1;
        other.tm_mon = 11;
        other.tm_mday = 31;
        time_t when = mktime(&other);
        gmtime_r(&when, &other);
        return iso_week(&other, year);
    }
    if (week == 53) {
        other.tm_year = tm->tm_year;
        other.tm_mon = 11;
        other.tm_mday = 31;
        time_t when = mktime(&other);
        gmtime_r(&when, &other);
        /* The year has 53 weeks only if it ends on Thursday or later. */
        int last = (other.tm_wday + 6) % 7;
        if (last < 3) {
            ++*year;
            return 1;
        }
    }
    return week;
}

size_t strftime(char *out, size_t size, const char *f, const struct tm *tm) {
    size_t len = 0;
    char part[64];
    for (; *f; f++) {
        if (*f != '%' || !f[1]) {
            part[0] = *f;
            part[1] = 0;
        } else {
            f++;
            /* Other calendars and digits do not exist here. */
            if ((*f == 'E' || *f == 'O') && f[1]) f++;
            const char *inside = NULL;
            int number = 0, year;
            const char *shape = "%02d";
            switch (*f) {
            case 'Y': number = tm->tm_year + 1900, shape = "%d"; break;
            case 'C': number = (tm->tm_year + 1900) / 100; break;
            case 'y': number = (tm->tm_year % 100 + 100) % 100; break;
            case 'm': number = tm->tm_mon + 1; break;
            case 'd': number = tm->tm_mday; break;
            case 'e': number = tm->tm_mday, shape = "%2d"; break;
            case 'H': number = tm->tm_hour; break;
            case 'k': number = tm->tm_hour, shape = "%2d"; break;
            case 'I': number = half_day(tm->tm_hour); break;
            case 'l': number = half_day(tm->tm_hour), shape = "%2d"; break;
            case 'M': number = tm->tm_min; break;
            case 'S': number = tm->tm_sec; break;
            case 'j': number = tm->tm_yday + 1, shape = "%03d"; break;
            case 'u': number = tm->tm_wday ? tm->tm_wday : 7, shape = "%d"; break;
            case 'w': number = tm->tm_wday, shape = "%d"; break;
            case 'U': number = (tm->tm_yday + 7 - tm->tm_wday) / 7; break;
            case 'W': number = (tm->tm_yday + 7 - (tm->tm_wday + 6) % 7) / 7; break;
            case 'V': number = iso_week(tm, &year); break;
            case 'G': iso_week(tm, &year), number = year, shape = "%d"; break;
            case 'g': iso_week(tm, &year), number = year % 100; break;
            case 'a': shape = NULL, snprintf(part, sizeof part, "%.3s", days[tm->tm_wday % 7]); break;
            case 'A': shape = NULL, strcpy(part, days[tm->tm_wday % 7]); break;
            case 'h':
            case 'b': shape = NULL, snprintf(part, sizeof part, "%.3s", months[tm->tm_mon % 12]); break;
            case 'B': shape = NULL, strcpy(part, months[tm->tm_mon % 12]); break;
            case 'p': shape = NULL, strcpy(part, tm->tm_hour < 12 ? "AM" : "PM"); break;
            case 'P': shape = NULL, strcpy(part, tm->tm_hour < 12 ? "am" : "pm"); break;
            case 's': {
                struct tm copy = *tm;
                shape = NULL, snprintf(part, sizeof part, "%lld", (long long)mktime(&copy));
                break;
            }
            /* There are no time zones. */
            case 'z': shape = NULL, strcpy(part, "+0000"); break;
            case 'Z': shape = NULL, strcpy(part, "UTC"); break;
            case 'n': shape = NULL, strcpy(part, "\n"); break;
            case 't': shape = NULL, strcpy(part, "\t"); break;
            case '%': shape = NULL, strcpy(part, "%"); break;
            case 'F': inside = "%Y-%m-%d"; break;
            case 'T':
            case 'X': inside = "%H:%M:%S"; break;
            case 'R': inside = "%H:%M"; break;
            case 'r': inside = "%I:%M:%S %p"; break;
            case 'D':
            case 'x': inside = "%m/%d/%y"; break;
            case 'c': inside = "%a %b %e %H:%M:%S %Y"; break;
            default: shape = NULL, snprintf(part, sizeof part, "%%%c", *f); break;
            }
            if (inside) strftime(part, sizeof part, inside, tm);
            else if (shape) snprintf(part, sizeof part, shape, number);
        }
        size_t n = strlen(part);
        if (len + n >= size) return 0;
        memcpy(out + len, part, n);
        len += n;
    }
    if (size) out[len] = 0;
    return len;
}

/* A number of at most `most` digits between `low` and `high`. */
static const char *number(const char *text, int most, int low, int high, int *out) {
    while (isspace((unsigned char)*text)) text++;
    int value = 0, digits = 0;
    for (; digits < most && isdigit((unsigned char)*text); digits++) value = value * 10 + (*text++ - '0');
    if (!digits || value < low || value > high) return NULL;
    *out = value;
    return text;
}

/* A whole name, or its first three letters. */
static const char *name(const char *text, const char *const *names, int count, int *out) {
    for (int i = 0; i < count; i++) {
        size_t len = strlen(names[i]);
        if (strncasecmp(text, names[i], len) != 0) {
            len = 3;
            if (strncasecmp(text, names[i], len) != 0) continue;
        }
        *out = i;
        return text + len;
    }
    return NULL;
}

char *strptime(const char *text, const char *f, struct tm *tm) {
    int value = 0, afternoon = -1;
    for (; *f && text; f++) {
        if (isspace((unsigned char)*f)) {
            while (isspace((unsigned char)*text)) text++;
            continue;
        }
        if (*f != '%' || !f[1]) {
            if (*text++ != *f) return NULL;
            continue;
        }
        f++;
        if ((*f == 'E' || *f == 'O') && f[1]) f++;
        const char *inside = NULL;
        switch (*f) {
        case 'Y':
            if ((text = number(text, 4, 0, 9999, &value))) tm->tm_year = value - 1900;
            break;
        case 'y':
            if ((text = number(text, 2, 0, 99, &value))) tm->tm_year = value < 69 ? value + 100 : value;
            break;
        case 'm':
            if ((text = number(text, 2, 1, 12, &value))) tm->tm_mon = value - 1;
            break;
        case 'd':
        case 'e': text = number(text, 2, 1, 31, &tm->tm_mday); break;
        case 'H':
        case 'k': text = number(text, 2, 0, 23, &tm->tm_hour); break;
        case 'I':
        case 'l':
            if ((text = number(text, 2, 1, 12, &value))) tm->tm_hour = value % 12;
            break;
        case 'M': text = number(text, 2, 0, 59, &tm->tm_min); break;
        case 'S': text = number(text, 2, 0, 60, &tm->tm_sec); break;
        case 'j':
            if ((text = number(text, 3, 1, 366, &value))) tm->tm_yday = value - 1;
            break;
        case 'p':
            if (strncasecmp(text, "am", 2) == 0) afternoon = 0;
            else if (strncasecmp(text, "pm", 2) == 0) afternoon = 1;
            else return NULL;
            text += 2;
            break;
        case 'a':
        case 'A': text = name(text, days, 7, &tm->tm_wday); break;
        case 'b':
        case 'B':
        case 'h': text = name(text, months, 12, &tm->tm_mon); break;
        case 's': {
            char *end;
            time_t when = (time_t)strtoll(text, &end, 10);
            if (end == text) return NULL;
            gmtime_r(&when, tm);
            text = end;
            break;
        }
        case 'n':
        case 't':
            while (isspace((unsigned char)*text)) text++;
            break;
        case '%':
            if (*text++ != '%') return NULL;
            break;
        case 'F': inside = "%Y-%m-%d"; break;
        case 'T':
        case 'X': inside = "%H:%M:%S"; break;
        case 'R': inside = "%H:%M"; break;
        case 'D':
        case 'x': inside = "%m/%d/%y"; break;
        case 'c': inside = "%a %b %e %H:%M:%S %Y"; break;
        default: return NULL;
        }
        if (inside) text = strptime(text, inside, tm);
    }
    if (text && afternoon == 1) tm->tm_hour = tm->tm_hour % 12 + 12;
    return (char *)text;
}
