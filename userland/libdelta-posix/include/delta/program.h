/* About the running program (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _DELTA_PROGRAM_H
#define _DELTA_PROGRAM_H

/* The path the program was started with (argv[0]), such as "/system/apps/Name.hsapp/exec" or
 * "/system/apps/Name.hsapp". Never NULL. */
const char *delta_program_path(void);

#endif
