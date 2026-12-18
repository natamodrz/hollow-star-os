/* Message catalogs (libdelta-posix, LGPL-2.1-or-later). There are none: catopen fails and catgets
 * gives the default text. */
#ifndef _NL_TYPES_H
#define _NL_TYPES_H
#ifdef __cplusplus
extern "C" {
#endif
#define NL_SETD 1
#define NL_CAT_LOCALE 1
typedef void *nl_catd;
typedef int nl_item;
nl_catd catopen(const char *name, int flag);
char *catgets(nl_catd catalog, int set, int number, const char *text);
int catclose(nl_catd catalog);
#ifdef __cplusplus
}
#endif
#endif
