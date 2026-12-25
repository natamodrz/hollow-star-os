/* Screens that a Wayland server lends to programs. Ours never does, so nothing is found. */
#ifndef _XF86DRMMODE_H_
#define _XF86DRMMODE_H_
#include <stddef.h>
#include <stdint.h>
#define DRM_MODE_TYPE_PREFERRED (1 << 3)
typedef struct {
    uint32_t clock;
    uint16_t hdisplay, hsync_start, hsync_end, htotal, hskew;
    uint16_t vdisplay, vsync_start, vsync_end, vtotal, vscan;
    uint32_t vrefresh, flags, type;
    char name[32];
} drmModeModeInfo, *drmModeModeInfoPtr;
typedef struct {
    int count_modes;
    drmModeModeInfoPtr modes;
    uint32_t mmWidth, mmHeight;
} drmModeConnector, *drmModeConnectorPtr;
static inline drmModeConnectorPtr drmModeGetConnectorCurrent(int fd, uint32_t id)
{
    (void)fd;
    (void)id;
    return NULL;
}
static inline void drmModeFreeConnector(drmModeConnectorPtr connector) { (void)connector; }
#endif
