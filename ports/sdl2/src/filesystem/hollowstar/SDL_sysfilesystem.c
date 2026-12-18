/*
  Hollow Star OS port of Simple DirectMedia Layer
  Copyright (C) 2026 Hollow Star OS authors

  This software is provided 'as-is', without any express or implied
  warranty.  In no event will the authors be held liable for any damages
  arising from the use of this software.

  Permission is granted to anyone to use this software for any purpose,
  including commercial applications, and to alter it and redistribute it
  freely, subject to the following restrictions:

  1. The origin of this software must not be misrepresented; you must not
     claim that you wrote the original software. If you use this software
     in a product, an acknowledgment in the product documentation would be
     appreciated but is not required.
  2. Altered source versions must be plainly marked as such, and must not be
     misrepresented as being the original software.
  3. This notice may not be removed or altered from any source distribution.
*/
#include "../../SDL_internal.h"

#ifdef SDL_FILESYSTEM_HOLLOWSTAR

/* Paths on Hollow Star OS. A program lives in a bundle such as /system/apps/Name.hsapp/ (its
 * file is Name.hsapp/exec); SDL_GetBasePath gives the bundle folder, where the program keeps its
 * files. Settings and saves go to /user/config/<org>/<app>/, inside the folder of the account. */

#include <errno.h>
#include <string.h>
#include <sys/stat.h>
#include <delta/program.h>

#include "SDL_error.h"
#include "SDL_filesystem.h"
#include "SDL_stdinc.h"

char *SDL_GetBasePath(void)
{
    const char *program = delta_program_path();
    const char *slash = SDL_strrchr(program, '/');
    size_t len;
    char *path;

    if (!slash) {
        return SDL_strdup("/system/apps/");
    }
    len = (size_t)(slash - program);
    /* "/system/apps/Name.hsapp" without "/exec": the bundle itself is the folder. */
    if (SDL_strcmp(slash, "/exec") != 0 && len > 0) {
        size_t whole = SDL_strlen(program);
        if (whole > 6 && SDL_strcmp(program + whole - 6, ".hsapp") == 0) {
            len = whole;
        }
    }
    path = (char *)SDL_malloc(len + 2);
    if (!path) {
        SDL_OutOfMemory();
        return NULL;
    }
    SDL_memcpy(path, program, len);
    path[len] = '/';
    path[len + 1] = '\0';
    return path;
}

static int make_folder(const char *path)
{
    if (mkdir(path, 0700) == 0 || errno == EEXIST) {
        return 0;
    }
    return SDL_SetError("Couldn't create folder %s: %s", path, strerror(errno));
}

char *SDL_GetPrefPath(const char *org, const char *app)
{
    const char *base = "/user/config/";
    size_t len;
    char *path;

    if (!app) {
        SDL_InvalidParamError("app");
        return NULL;
    }
    if (!org) {
        org = "";
    }
    len = SDL_strlen(base) + SDL_strlen(org) + SDL_strlen(app) + 3;
    path = (char *)SDL_malloc(len);
    if (!path) {
        SDL_OutOfMemory();
        return NULL;
    }
    /* A fresh account (or the serial console, with no account) may have no settings folder yet. */
    if (make_folder("/user/config") < 0) {
        SDL_free(path);
        return NULL;
    }
    SDL_strlcpy(path, base, len);
    if (*org) {
        SDL_strlcat(path, org, len);
        if (make_folder(path) < 0) {
            SDL_free(path);
            return NULL;
        }
        SDL_strlcat(path, "/", len);
    }
    SDL_strlcat(path, app, len);
    if (make_folder(path) < 0) {
        SDL_free(path);
        return NULL;
    }
    SDL_strlcat(path, "/", len);
    return path;
}

#endif /* SDL_FILESYSTEM_HOLLOWSTAR */
