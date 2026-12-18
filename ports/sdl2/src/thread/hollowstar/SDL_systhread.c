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

/* Threads for Hollow Star OS: kernel threads through the pthreads of libdelta-posix. Mutexes,
 * condition variables and thread-local data come from src/thread/pthread, semaphores from
 * src/thread/generic. The kernel has no per-thread names or priorities for programs yet. */

#include <pthread.h>

#include "SDL_thread.h"
#include "../SDL_thread_c.h"
#include "../SDL_systhread.h"

static void *RunThread(void *data)
{
    SDL_RunThread((SDL_Thread *)data);
    return NULL;
}

int SDL_SYS_CreateThread(SDL_Thread *thread)
{
    pthread_attr_t type;

    if (pthread_attr_init(&type) != 0) {
        return SDL_SetError("Couldn't initialize pthread attributes");
    }
    pthread_attr_setdetachstate(&type, PTHREAD_CREATE_JOINABLE);
    if (pthread_create(&thread->handle, &type, RunThread, thread) != 0) {
        pthread_attr_destroy(&type);
        return SDL_SetError("Not enough resources to create thread");
    }
    pthread_attr_destroy(&type);
    return 0;
}

void SDL_SYS_SetupThread(const char *name)
{
    (void)name;
}

SDL_threadID SDL_ThreadID(void)
{
    return (SDL_threadID)pthread_self();
}

int SDL_SYS_SetThreadPriority(SDL_ThreadPriority priority)
{
    (void)priority;
    return 0;
}

void SDL_SYS_WaitThread(SDL_Thread *thread)
{
    pthread_join(thread->handle, NULL);
}

void SDL_SYS_DetachThread(SDL_Thread *thread)
{
    pthread_detach(thread->handle);
}
