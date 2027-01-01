/* Windows of X11 and Wayland for driver.c. A swapchain is made of usual pictures. To show one, the graphics
 * processor copies it into memory that the program sees too, and from there it goes to the server. */

void *dlopen(const char *name, int how);
void *dlsym(void *library, const char *name);
int memfd_create(const char *name, unsigned int flags);
int ftruncate(int fd, long length);
void *mmap(void *at, size_t length, int protection, int flags, int fd, long offset);
int munmap(void *at, size_t length);
int close(int fd);

/* Surfaces, as the loader of Khronos makes them (vk_icd.h). */
enum { WAYLAND = 1, XCB = 3, XLIB = 4 };
struct surface {
    int32_t platform;
    void *connection;
    uintptr_t window; /* of Wayland: an address, of XCB: 32 bits */
};

enum { MOST_PICTURES = 8, SHARED = 3 };

struct picture {
    VkImage image;
    VkDeviceMemory memory, copied;
    VkBuffer buffer;
    VkCommandBuffer commands;
    VkFence fence;
    uint8_t *pixels;
};

/* Memory that a server of Wayland shows. */
struct shared { void *buffer; uint8_t *pixels; int busy; };

struct swapchain {
    struct object object; /* number 0 */
    const struct surface *surface;
    uint32_t w, h, count, next;
    int waits; /* for the next picture of the screen */
    uint64_t due;
    VkCommandPool pool;
    struct picture pictures[MOST_PICTURES];
    /* X11 */
    void *gc;
    uint32_t gc_number, depth;
    /* Wayland */
    void *queue, *registry, *shm;
    struct shared shared[SHARED];
};

/* ------------------------------------------------------------------ X11 */

static struct {
    uint32_t (*get_geometry)(void *, uint32_t);
    uint8_t *(*geometry)(void *, uint32_t, void *);
    uint32_t (*id)(void *);
    uint32_t (*create_gc)(void *, uint32_t, uint32_t, uint32_t, const void *);
    uint32_t (*free_gc)(void *, uint32_t);
    uint32_t (*put)(void *, uint8_t, uint32_t, uint32_t, uint16_t, uint16_t, int16_t, int16_t, uint8_t, uint8_t, uint32_t,
                    const uint8_t *);
    uint32_t (*most)(void *);
    int (*flush)(void *);
} xcb;

static struct {
    int (*geometry)(void *, unsigned long, unsigned long *, int *, int *, unsigned *, unsigned *, unsigned *, unsigned *);
    void *(*create_gc)(void *, unsigned long, unsigned long, void *);
    int (*free_gc)(void *, void *);
    int (*screen)(void *);
    void *(*visual)(void *, int);
    void *(*image)(void *, void *, unsigned, int, int, char *, unsigned, unsigned, int, int);
    int (*put)(void *, unsigned long, void *, void *, int, int, int, int, unsigned, unsigned);
    int (*free_memory)(void *);
    int (*flush)(void *);
} xlib;

/* Fills a structure with functions of a library. */
static int load(const char *library, const char *const *symbols, void *to, uint32_t count) {
    void **places = to, *open = places[count - 1] ? 0 : dlopen(library, 1 | 256);
    if (places[count - 1]) return 1;
    for (uint32_t i = 0; open && i < count; i++)
        if (!(places[i] = dlsym(open, symbols[i]))) return places[count - 1] = 0, 0;
    return open != 0;
}

static int load_x(int platform) {
    static const char *const xcb_names[] = {"xcb_get_geometry", "xcb_get_geometry_reply", "xcb_generate_id", "xcb_create_gc",
                                            "xcb_free_gc", "xcb_put_image", "xcb_get_maximum_request_length", "xcb_flush"};
    static const char *const xlib_names[] = {"XGetGeometry", "XCreateGC", "XFreeGC", "XDefaultScreen", "XDefaultVisual",
                                             "XCreateImage", "XPutImage", "XFree", "XFlush"};
    return platform == XCB ? load("libxcb.so.1", xcb_names, &xcb, COUNT(xcb_names))
                           : load("libX11.so.6", xlib_names, &xlib, COUNT(xlib_names));
}

/* Size of a window, and its depth. 0: it is gone. */
static int measure(const struct surface *s, uint32_t *w, uint32_t *h, uint32_t *depth) {
    if (!load_x(s->platform)) return 0;
    if (s->platform == XCB) {
        uint8_t *r = xcb.geometry(s->connection, xcb.get_geometry(s->connection, (uint32_t)s->window), 0);
        if (!r) return 0;
        *w = *(uint16_t *)(r + 16), *h = *(uint16_t *)(r + 18), *depth = r[1];
        free(r);
        return 1;
    }
    unsigned long root;
    int x, y;
    unsigned edge;
    return xlib.geometry(s->connection, s->window, &root, &x, &y, w, h, &edge, depth);
}

static void show_x(struct swapchain *c, const uint8_t *pixels) {
    void *to = c->surface->connection;
    uintptr_t window = c->surface->window;
    if (c->surface->platform == XLIB) {
        if (!c->gc) c->gc = xlib.create_gc(to, window, 0, 0);
        void *image = xlib.image(to, xlib.visual(to, xlib.screen(to)), c->depth, 2, 0, (char *)pixels, c->w, c->h, 32,
                                 (int)c->w * 4);
        if (!image) return;
        xlib.put(to, window, c->gc, image, 0, 0, 0, 0, c->w, c->h);
        xlib.free_memory(image);
        xlib.flush(to);
        return;
    }
    if (!c->gc_number) xcb.create_gc(to, c->gc_number = xcb.id(to), (uint32_t)window, 0, 0);
    uint32_t rows = (xcb.most(to) * 4 - 64) / (c->w * 4);
    if (!rows) rows = 1;
    for (uint32_t y = 0; y < c->h; y += rows) {
        uint32_t n = c->h - y < rows ? c->h - y : rows;
        xcb.put(to, 2, (uint32_t)window, c->gc_number, (uint16_t)c->w, (uint16_t)n, 0, (int16_t)y, 0, (uint8_t)c->depth,
                n * c->w * 4, pixels + (size_t)y * c->w * 4);
    }
    xcb.flush(to);
}

/* ------------------------------------------------------------------ Wayland */

static struct {
    void *(*queue)(void *);
    void (*end_queue)(void *);
    void *(*wrap)(void *);
    void (*unwrap)(void *);
    void (*set_queue)(void *, void *);
    int (*roundtrip)(void *, void *);
    void *(*make)(void *, uint32_t, const void *, ...);
    void *(*make_version)(void *, uint32_t, const void *, uint32_t, ...);
    void (*say)(void *, uint32_t, ...);
    int (*listen)(void *, void (**)(void), void *);
    uint32_t (*version)(void *);
    const void *registry_kind, *shm_kind, *pool_kind, *buffer_kind;
    int (*flush)(void *);
    void (*end)(void *);
} wl;

static int load_wayland(void) {
    static const char *const names[] = {
        "wl_display_create_queue", "wl_event_queue_destroy", "wl_proxy_create_wrapper", "wl_proxy_wrapper_destroy",
        "wl_proxy_set_queue", "wl_display_roundtrip_queue", "wl_proxy_marshal_constructor",
        "wl_proxy_marshal_constructor_versioned", "wl_proxy_marshal", "wl_proxy_add_listener", "wl_proxy_get_version",
        "wl_registry_interface", "wl_shm_interface", "wl_shm_pool_interface", "wl_buffer_interface", "wl_display_flush",
        "wl_proxy_destroy"};
    return load("libwayland-client.so.0", names, &wl, COUNT(names));
}

static void found(void *data, void *registry, uint32_t name, const char *kind, uint32_t version) {
    struct swapchain *c = data;
    (void)version;
    if (!strcmp(kind, "wl_shm")) c->shm = wl.make_version(registry, 0, wl.shm_kind, 1, name, "wl_shm", 1, (void *)0);
}
static void lost(void *data, void *registry, uint32_t name) { (void)data, (void)registry, (void)name; }
static void released(void *data, void *buffer) {
    (void)buffer;
    ((struct shared *)data)->busy = 0;
}

static int begin_wayland(struct swapchain *c) {
    static void (*const registry_events[])(void) = {(void (*)(void))found, (void (*)(void))lost};
    static void (*const buffer_events[])(void) = {(void (*)(void))released};
    void *display = c->surface->connection;
    size_t size = (size_t)c->w * c->h * 4;
    if (!load_wayland() || !(c->queue = wl.queue(display))) return 0;
    /* Events for this driver must not wait until the program asks for its own. */
    void *mine = wl.wrap(display);
    if (!mine) return 0;
    wl.set_queue(mine, c->queue);
    c->registry = wl.make(mine, 1, wl.registry_kind, (void *)0);
    wl.unwrap(mine);
    if (!c->registry) return 0;
    wl.listen(c->registry, (void (**)(void))registry_events, c);
    wl.roundtrip(display, c->queue);
    if (!c->shm) return 0;
    for (int i = 0; i < SHARED; i++) {
        struct shared *s = &c->shared[i];
        int fd = memfd_create("vulkan", 1);
        if (fd < 0) return 0;
        uint8_t *at = ftruncate(fd, (long)size) ? (void *)-1 : mmap(0, size, 3, 1, fd, 0);
        void *pool = at == (void *)-1 ? 0 : wl.make(c->shm, 0, wl.pool_kind, (void *)0, fd, (int32_t)size);
        if (pool) {
            /* 0: colors with transparency, 1: without */
            s->buffer = wl.make(pool, 0, wl.buffer_kind, (void *)0, 0, (int32_t)c->w, (int32_t)c->h, (int32_t)c->w * 4, c->depth);
            wl.say(pool, 1);
            wl.end(pool);
        }
        if (at != (void *)-1) s->pixels = at;
        if (s->buffer) wl.listen(s->buffer, (void (**)(void))buffer_events, s);
        wl.flush(display);
        close(fd);
        if (!s->buffer) return 0;
    }
    return 1;
}

static void end_wayland(struct swapchain *c) {
    for (int i = 0; i < SHARED; i++) {
        struct shared *s = &c->shared[i];
        if (s->buffer) wl.say(s->buffer, 0), wl.end(s->buffer);
        if (s->pixels) munmap(s->pixels, (size_t)c->w * c->h * 4);
    }
    if (c->shm) wl.end(c->shm);
    if (c->registry) wl.end(c->registry);
    if (c->queue) wl.flush(c->surface->connection), wl.end_queue(c->queue);
}

static void show_wayland(struct swapchain *c, const uint8_t *pixels) {
    void *display = c->surface->connection, *window = (void *)c->surface->window;
    struct shared *free_one = 0;
    for (int turn = 0; !free_one && turn < 50; turn++) {
        for (int i = 0; i < SHARED && !free_one; i++)
            if (!c->shared[i].busy) free_one = &c->shared[i];
        if (free_one) break;
        if (wl.roundtrip(display, c->queue) < 0) return;
        if (turn) nanosleep((long[]){0, 1000000}, 0);
    }
    if (!free_one) return; /* This picture stays out. */
    memcpy(free_one->pixels, pixels, (size_t)c->w * c->h * 4);
    free_one->busy = 1;
    wl.say(window, 1, free_one->buffer, 0, 0);
    wl.say(window, wl.version(window) >= 4 ? 9 : 2, 0, 0, 0x7FFFFFFF, 0x7FFFFFFF);
    wl.say(window, 6);
    wl.flush(display);
}

/* ------------------------------------------------------------------ surfaces */

static VkResult vkGetPhysicalDeviceSurfaceSupportKHR(VkPhysicalDevice device, uint32_t family, VkSurfaceKHR surface,
                                                     VkBool32 *to) {
    (void)device, (void)family;
    int platform = ((const struct surface *)(uintptr_t)surface)->platform;
    *to = platform == WAYLAND ? load_wayland() : (platform == XCB || platform == XLIB) && load_x(platform);
    return VK_SUCCESS;
}

static VkBool32 presents(VkPhysicalDevice device, uint32_t family) {
    (void)device, (void)family;
    return VK_TRUE;
}

static VkResult vkGetPhysicalDeviceSurfaceCapabilitiesKHR(VkPhysicalDevice device, VkSurfaceKHR surface,
                                                          VkSurfaceCapabilitiesKHR *to) {
    (void)device;
    const struct surface *s = (const void *)(uintptr_t)surface;
    *to = (VkSurfaceCapabilitiesKHR){
        .minImageCount = 2, .maxImageCount = MOST_PICTURES, .currentExtent = {~0u, ~0u}, .minImageExtent = {1, 1},
        .maxImageExtent = {8192, 8192}, .maxImageArrayLayers = 1, .supportedTransforms = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
        .currentTransform = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
        .supportedCompositeAlpha = VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
        .supportedUsageFlags = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
                               VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT |
                               VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT};
    if (s->platform == WAYLAND) {
        to->supportedCompositeAlpha |= VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR;
        return VK_SUCCESS;
    }
    uint32_t depth;
    if (!measure(s, &to->currentExtent.width, &to->currentExtent.height, &depth)) return VK_ERROR_SURFACE_LOST_KHR;
    to->minImageExtent = to->maxImageExtent = to->currentExtent;
    return VK_SUCCESS;
}

static VkResult vkGetPhysicalDeviceSurfaceCapabilities2KHR(VkPhysicalDevice device, const VkPhysicalDeviceSurfaceInfo2KHR *info,
                                                           VkSurfaceCapabilities2KHR *to) {
    return vkGetPhysicalDeviceSurfaceCapabilitiesKHR(device, info->surface, &to->surfaceCapabilities);
}

static const VkFormat window_formats[] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_B8G8R8A8_SRGB};
static const VkPresentModeKHR window_modes[] = {VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_MAILBOX_KHR,
                                                VK_PRESENT_MODE_IMMEDIATE_KHR};

/* How many of `total` things fit into a list of the program, which may be missing. */
static VkResult fit(uint32_t total, uint32_t *count, int listed) {
    uint32_t most = *count;
    *count = !listed || total < most ? total : most;
    return listed && most < total ? VK_INCOMPLETE : VK_SUCCESS;
}

static VkResult vkGetPhysicalDeviceSurfaceFormatsKHR(VkPhysicalDevice device, VkSurfaceKHR surface, uint32_t *count,
                                                     VkSurfaceFormatKHR *to) {
    (void)device, (void)surface;
    VkResult result = fit(COUNT(window_formats), count, to != 0);
    for (uint32_t i = 0; to && i < *count; i++)
        to[i] = (VkSurfaceFormatKHR){window_formats[i], VK_COLOR_SPACE_SRGB_NONLINEAR_KHR};
    return result;
}

static VkResult vkGetPhysicalDeviceSurfaceFormats2KHR(VkPhysicalDevice device, const VkPhysicalDeviceSurfaceInfo2KHR *info,
                                                      uint32_t *count, VkSurfaceFormat2KHR *to) {
    (void)device, (void)info;
    VkResult result = fit(COUNT(window_formats), count, to != 0);
    for (uint32_t i = 0; to && i < *count; i++)
        to[i].surfaceFormat = (VkSurfaceFormatKHR){window_formats[i], VK_COLOR_SPACE_SRGB_NONLINEAR_KHR};
    return result;
}

static VkResult vkGetPhysicalDeviceSurfacePresentModesKHR(VkPhysicalDevice device, VkSurfaceKHR surface, uint32_t *count,
                                                          VkPresentModeKHR *to) {
    (void)device, (void)surface;
    VkResult result = fit(COUNT(window_modes), count, to != 0);
    for (uint32_t i = 0; to && i < *count; i++) to[i] = window_modes[i];
    return result;
}

static VkResult vkGetPhysicalDevicePresentRectanglesKHR(VkPhysicalDevice device, VkSurfaceKHR surface, uint32_t *count,
                                                        VkRect2D *to) {
    VkSurfaceCapabilitiesKHR now;
    VkResult result = vkGetPhysicalDeviceSurfaceCapabilitiesKHR(device, surface, &now);
    if (result) return result;
    result = fit(1, count, to != 0);
    if (to && *count) *to = (VkRect2D){{0, 0}, now.currentExtent};
    return result;
}

/* ------------------------------------------------------------------ swapchains */

static uint32_t memory_type(struct device *d, uint32_t allowed, uint32_t flags) {
    for (uint32_t i = 0; i < d->memory.memoryTypeCount; i++)
        if (allowed >> i & 1 && (d->memory.memoryTypes[i].propertyFlags & flags) == flags) return i;
    return 0;
}

static void vkDestroySwapchainKHR(VkDevice device, VkSwapchainKHR swapchain, const VkAllocationCallbacks *a) {
    struct swapchain *c = (struct swapchain *)(uintptr_t)swapchain;
    if (!c) return;
    vkDeviceWaitIdle(device);
    for (uint32_t i = 0; i < c->count; i++) {
        struct picture *p = &c->pictures[i];
        if (p->fence) auto_vkDestroyFence(device, p->fence, a);
        if (p->buffer) auto_vkDestroyBuffer(device, p->buffer, a);
        if (p->image) auto_vkDestroyImage(device, p->image, a);
        vkFreeMemory(device, p->copied, a);
        vkFreeMemory(device, p->memory, a);
    }
    if (c->pool) vkDestroyCommandPool(device, c->pool, a);
    if (c->surface->platform == WAYLAND) end_wayland(c);
    else if (c->gc) xlib.free_gc(c->surface->connection, c->gc);
    else if (c->gc_number) xcb.free_gc(c->surface->connection, c->gc_number);
    free(c);
}

static VkResult make_picture(VkDevice device, struct swapchain *c, struct picture *p, const VkSwapchainCreateInfoKHR *info) {
    struct device *d = OBJECT(device)->more;
    const VkBaseInStructure *list = info->pNext;
    while (list && list->sType != VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO) list = list->pNext;
    VkImageFormatListCreateInfo formats = {0};
    if (list) formats = *(const VkImageFormatListCreateInfo *)list, formats.pNext = 0;
    int changes = (info->flags & VK_SWAPCHAIN_CREATE_MUTABLE_FORMAT_BIT_KHR) != 0;
    VkImageCreateInfo image = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext = changes && list ? &formats : 0,
        .flags = changes ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT : 0,
        .imageType = VK_IMAGE_TYPE_2D, .format = info->imageFormat, .extent = {c->w, c->h, 1}, .mipLevels = 1,
        .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .usage = info->imageUsage | VK_IMAGE_USAGE_TRANSFER_SRC_BIT};
    VkBufferCreateInfo buffer = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = (VkDeviceSize)c->w * c->h * 4,
                                 .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT};
    VkResult result;
    VkMemoryRequirements needs;
    VkMemoryAllocateInfo room = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO};
    if ((result = auto_vkCreateImage(device, &image, 0, &p->image))) return result;
    auto_vkGetImageMemoryRequirements(device, p->image, &needs);
    room.allocationSize = needs.size;
    room.memoryTypeIndex = memory_type(d, needs.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if ((result = vkAllocateMemory(device, &room, 0, &p->memory))) return result;
    vkBindImageMemory(device, p->image, p->memory, 0);

    if ((result = vkCreateBuffer(device, &buffer, 0, &p->buffer))) return result;
    auto_vkGetBufferMemoryRequirements(device, p->buffer, &needs);
    room.allocationSize = needs.size;
    room.memoryTypeIndex = memory_type(d, needs.memoryTypeBits,
                                       VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    if ((result = vkAllocateMemory(device, &room, 0, &p->copied))) return result;
    vkBindBufferMemory(device, p->buffer, p->copied, 0);
    void *at;
    if ((result = vkMapMemory(device, p->copied, 0, VK_WHOLE_SIZE, 0, &at))) return result;
    p->pixels = at;
    /* Only `vkQueuePresentKHR` copies it. */
    ((struct memory *)OBJECT(p->copied)->more)->mapped = 0;

    VkFenceCreateInfo fence = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
    if ((result = auto_vkCreateFence(device, &fence, 0, &p->fence))) return result;
    VkCommandBufferAllocateInfo one = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = c->pool,
                                       .commandBufferCount = 1};
    if ((result = vkAllocateCommandBuffers(device, &one, &p->commands))) return result;
    VkCommandBufferBeginInfo begin = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    VkImageMemoryBarrier change = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT,
        .dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT, .oldLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        .newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
        .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = p->image,
        .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    VkBufferMemoryBarrier seen = {
        .sType = VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT,
        .dstAccessMask = VK_ACCESS_HOST_READ_BIT, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
        .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = p->buffer, .size = VK_WHOLE_SIZE};
    VkBufferImageCopy copy = {.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, .imageExtent = {c->w, c->h, 1}};
    vkBeginCommandBuffer(p->commands, &begin);
    auto_vkCmdPipelineBarrier(p->commands, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1,
                              &change);
    auto_vkCmdCopyImageToBuffer(p->commands, p->image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, p->buffer, 1, &copy);
    change.srcAccessMask = 0, change.dstAccessMask = 0;
    change.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, change.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
    auto_vkCmdPipelineBarrier(p->commands, VK_PIPELINE_STAGE_TRANSFER_BIT,
                              VK_PIPELINE_STAGE_HOST_BIT | VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, 0, 1, &seen, 1, &change);
    return auto_vkEndCommandBuffer(p->commands);
}

static VkResult vkCreateSwapchainKHR(VkDevice device, const VkSwapchainCreateInfoKHR *info, const VkAllocationCallbacks *a,
                                     VkSwapchainKHR *to) {
    struct swapchain *c = calloc(1, sizeof *c);
    if (!c) return VK_ERROR_OUT_OF_HOST_MEMORY;
    c->surface = (const void *)(uintptr_t)info->surface;
    c->w = info->imageExtent.width, c->h = info->imageExtent.height;
    c->waits = info->presentMode == VK_PRESENT_MODE_FIFO_KHR;
    uint32_t count = info->minImageCount < 2 ? 2 : info->minImageCount, w, h;
    if (count > MOST_PICTURES) count = MOST_PICTURES;
    VkResult result = VK_SUCCESS;
    if (c->surface->platform == WAYLAND) {
        c->depth = info->compositeAlpha == VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
        if (!begin_wayland(c)) result = VK_ERROR_INITIALIZATION_FAILED;
    } else if (!measure(c->surface, &w, &h, &c->depth)) {
        result = VK_ERROR_SURFACE_LOST_KHR;
    }
    VkCommandPoolCreateInfo pool = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
    struct object *queue = ((struct device *)OBJECT(device)->more)->queues;
    if (queue) pool.queueFamilyIndex = queue->a;
    if (!result) result = auto_vkCreateCommandPool(device, &pool, 0, &c->pool);
    while (!result && c->count < count) result = make_picture(device, c, &c->pictures[c->count++], info);
    *to = (uint64_t)(uintptr_t)c;
    if (result) vkDestroySwapchainKHR(device, *to, a), *to = 0;
    return result;
}

static VkResult vkGetSwapchainImagesKHR(VkDevice device, VkSwapchainKHR swapchain, uint32_t *count, VkImage *to) {
    (void)device;
    struct swapchain *c = (struct swapchain *)(uintptr_t)swapchain;
    VkResult result = fit(c->count, count, to != 0);
    for (uint32_t i = 0; to && i < *count; i++) to[i] = c->pictures[i].image;
    return result;
}

/* All pictures before are finished already, so the next one is free at once. */
static VkResult vkAcquireNextImageKHR(VkDevice device, VkSwapchainKHR swapchain, uint64_t limit, VkSemaphore semaphore,
                                      VkFence fence, uint32_t *to) {
    (void)limit;
    struct swapchain *c = (struct swapchain *)(uintptr_t)swapchain;
    VkQueue queue = (VkQueue)((struct device *)OBJECT(device)->more)->queues;
    if (!queue) vkGetDeviceQueue(device, 0, 0, &queue);
    VkSubmitInfo nothing = {.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .signalSemaphoreCount = semaphore != 0,
                            .pSignalSemaphores = &semaphore};
    args_vkQueueSubmit args = {queue, 1, &nothing, fence};
    *to = c->next;
    c->next = (c->next + 1) % c->count;
    return (VkResult)ask(C_vkQueueSubmit, &args, 0);
}

static VkResult vkAcquireNextImage2KHR(VkDevice device, const VkAcquireNextImageInfoKHR *info, uint32_t *to) {
    return vkAcquireNextImageKHR(device, info->swapchain, info->timeout, info->semaphore, info->fence, to);
}

static VkResult show(VkQueue queue, struct swapchain *c, struct picture *p, const VkPresentInfoKHR *info, int first) {
    VkDevice device = (VkDevice)OBJECT(queue)->device;
    VkPipelineStageFlags stages[16];
    uint32_t waits = first ? info->waitSemaphoreCount : 0;
    if (waits > COUNT(stages)) return VK_ERROR_OUT_OF_HOST_MEMORY;
    for (uint32_t i = 0; i < waits; i++) stages[i] = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
    VkSubmitInfo work = {.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = waits,
                         .pWaitSemaphores = info->pWaitSemaphores, .pWaitDstStageMask = stages, .commandBufferCount = 1,
                         .pCommandBuffers = &p->commands};
    args_vkQueueSubmit args = {queue, 1, &work, p->fence};
    ask(C_vkQueueSubmit, &args, 0);
    args_vkWaitForFences wait = {device, 1, &p->fence, VK_TRUE, 2000000};
    int64_t result;
    while ((result = ask(C_vkWaitForFences, &wait, 1)) == VK_TIMEOUT) sched_yield();
    if (result) return (VkResult)result;
    auto_vkResetFences(device, 1, &p->fence);
    pthread_mutex_lock(&lock);
    struct memory *m = OBJECT(p->copied)->more;
    copy_part(m, 0, (uint64_t)c->w * c->h * 4, COPY_BACK | COPY_ALL);
    int fine = delta_vulkan_wait();
    pthread_mutex_unlock(&lock);
    if (!fine) return VK_ERROR_DEVICE_LOST;

    if (c->waits) {
        uint64_t now = nanoseconds(), step = 16666667;
        if (c->due > now && c->due - now < step * 2) nanosleep((long[]){0, (long)(c->due - now)}, 0);
        else c->due = now;
        c->due += step;
    }
    if (c->surface->platform == WAYLAND) return show_wayland(c, p->pixels), VK_SUCCESS;
    uint32_t w, h, depth;
    /* Waits for the server too, so that not many pictures are on their way. */
    if (!measure(c->surface, &w, &h, &depth)) return VK_ERROR_SURFACE_LOST_KHR;
    show_x(c, p->pixels);
    return w == c->w && h == c->h ? VK_SUCCESS : VK_ERROR_OUT_OF_DATE_KHR;
}

static VkResult vkQueuePresentKHR(VkQueue queue, const VkPresentInfoKHR *info) {
    VkResult all = VK_SUCCESS;
    for (uint32_t i = 0; i < info->swapchainCount; i++) {
        struct swapchain *c = (struct swapchain *)(uintptr_t)info->pSwapchains[i];
        VkResult one = show(queue, c, &c->pictures[info->pImageIndices[i] % c->count], info, !i);
        if (info->pResults) info->pResults[i] = one;
        if (one) all = one;
    }
    return all;
}

static VkResult vkGetDeviceGroupPresentCapabilitiesKHR(VkDevice device, VkDeviceGroupPresentCapabilitiesKHR *to) {
    (void)device;
    memset(to->presentMask, 0, sizeof to->presentMask);
    to->presentMask[0] = 1;
    to->modes = VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR;
    return VK_SUCCESS;
}

static VkResult vkGetDeviceGroupSurfacePresentModesKHR(VkDevice device, VkSurfaceKHR surface,
                                                       VkDeviceGroupPresentModeFlagsKHR *to) {
    (void)device, (void)surface;
    *to = VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR;
    return VK_SUCCESS;
}

#define WINDOW_NAMES(X) \
    X("vkGetPhysicalDeviceSurfaceSupportKHR", vkGetPhysicalDeviceSurfaceSupportKHR, 2) \
    X("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", vkGetPhysicalDeviceSurfaceCapabilitiesKHR, 2) \
    X("vkGetPhysicalDeviceSurfaceCapabilities2KHR", vkGetPhysicalDeviceSurfaceCapabilities2KHR, 2) \
    X("vkGetPhysicalDeviceSurfaceFormatsKHR", vkGetPhysicalDeviceSurfaceFormatsKHR, 2) \
    X("vkGetPhysicalDeviceSurfaceFormats2KHR", vkGetPhysicalDeviceSurfaceFormats2KHR, 2) \
    X("vkGetPhysicalDeviceSurfacePresentModesKHR", vkGetPhysicalDeviceSurfacePresentModesKHR, 2) \
    X("vkGetPhysicalDeviceXcbPresentationSupportKHR", presents, 2) \
    X("vkGetPhysicalDeviceXlibPresentationSupportKHR", presents, 2) \
    X("vkGetPhysicalDeviceWaylandPresentationSupportKHR", presents, 2) \
    X("vkGetPhysicalDevicePresentRectanglesKHR", vkGetPhysicalDevicePresentRectanglesKHR, 2) \
    X("vkCreateSwapchainKHR", vkCreateSwapchainKHR, 3) \
    X("vkDestroySwapchainKHR", vkDestroySwapchainKHR, 3) \
    X("vkGetSwapchainImagesKHR", vkGetSwapchainImagesKHR, 3) \
    X("vkAcquireNextImageKHR", vkAcquireNextImageKHR, 3) \
    X("vkAcquireNextImage2KHR", vkAcquireNextImage2KHR, 3) \
    X("vkQueuePresentKHR", vkQueuePresentKHR, 3) \
    X("vkGetDeviceGroupPresentCapabilitiesKHR", vkGetDeviceGroupPresentCapabilitiesKHR, 3) \
    X("vkGetDeviceGroupSurfacePresentModesKHR", vkGetDeviceGroupSurfacePresentModesKHR, 3)
