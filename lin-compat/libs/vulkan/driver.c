/* libvulkan_hollow.so: a Vulkan driver for programs made for Linux. The graphics processor of the Mac
 * around a virtual machine does the work: each call goes to Hollow Star VM as a message (pack.h), which
 * `linux` passes on in the same process. Calls without an answer are collected first.
 *
 * Memory that a program maps is there twice, because pages of the Mac have another size. Before work
 * begins, the app copies what the program has changed, and when work has ended, what the graphics
 * processor has changed. */
#include "driver.h"

static pthread_mutex_t lock = NEW_LOCK;
/* 0 not asked, 1 works, -1 there is no such graphics processor. */
static int works;
static uint8_t *out;
static size_t used, room;
static uint8_t *answer;
static size_t answer_room;

/* ------------------------------------------------------------------ objects */

static uint32_t *free_numbers, free_count, free_room, next_number = 1;

struct object *new_object(uint32_t type) {
    struct object *o = calloc(1, sizeof *o);
    if (!o) return 0;
    o->magic = 0x01CDC0DE; /* The loader puts its own address here. */
    o->type = type;
    o->number = free_count ? free_numbers[--free_count] : next_number < MOST_NUMBER ? next_number++ : 0;
    if (!o->number) free(o), o = 0;
    return o;
}

static void adopt(struct object *parent, struct object *o) {
    o->parent = parent, o->next = parent->children;
    parent->children = o;
}

/* With the lock. */
static void drop_locked(struct object *o) {
    if (!o) return;
    if (o->parent) {
        struct object **at = &o->parent->children;
        while (*at && *at != o) at = &(*at)->next;
        if (*at) *at = o->next;
    }
    while (o->children) drop_locked(o->children);
    if (free_count == free_room) {
        uint32_t *more = realloc(free_numbers, (free_room * 2 + 256) * sizeof *more);
        if (more) free_numbers = more, free_room = free_room * 2 + 256;
    }
    if (free_count < free_room) free_numbers[free_count++] = o->number;
    free(o->more);
    free(o);
}

void drop(struct object *o) {
    pthread_mutex_lock(&lock);
    drop_locked(o);
    pthread_mutex_unlock(&lock);
}

static uint32_t number_of(uint64_t handle) { return handle ? OBJECT(handle)->number : 0; }

/* ------------------------------------------------------------------ messages */

struct packer {
    uint8_t *at, *end;
    int full, broken;
    size_t back;
    uint32_t givens, made;
    struct given given[MOST_GIVEN];
    uint64_t *handles[MOST_GIVEN]; /* places of the program for new handles */
    uint32_t counts[MOST_GIVEN];
};

static uint8_t *take_room(struct packer *p, uint64_t size) {
    if (size > (uint64_t)(p->end - p->at) || ROUND8(size) > (size_t)(p->end - p->at)) return p->full = 1, (uint8_t *)0;
    uint8_t *at = p->at;
    if (size & 7) memset(at + ROUND8(size) - 8, 0, 8);
    p->at += ROUND8(size);
    return at;
}

/* Whether Vulkan looks at a pointer at all. */
static int wanted(const struct field *f, const void *structure) {
    const VkWriteDescriptorSet *write = structure;
    const VkDescriptorSetLayoutBinding *binding = structure;
    const VkGraphicsPipelineCreateInfo *pipeline = structure;
    switch (f->when) {
    case WHEN_IMAGE: return write->descriptorType <= 3 || write->descriptorType == VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT;
    case WHEN_TEXEL: return write->descriptorType == 4 || write->descriptorType == 5;
    case WHEN_BUFFER: return write->descriptorType >= 6 && write->descriptorType <= 9;
    case WHEN_SAMPLER: return binding->descriptorType <= 1;
    case WHEN_SHARED_BUFFER: return ((const VkBufferCreateInfo *)structure)->sharingMode == VK_SHARING_MODE_CONCURRENT;
    case WHEN_SHARED_IMAGE: return ((const VkImageCreateInfo *)structure)->sharingMode == VK_SHARING_MODE_CONCURRENT;
    case WHEN_TESSELLATION:
        for (uint32_t i = 0; i < pipeline->stageCount; i++)
            if (pipeline->pStages[i].stage == VK_SHADER_STAGE_TESSELLATION_CONTROL_BIT) return 1;
        return 0;
    case WHEN_PIXELS: {
        const VkPipelineDynamicStateCreateInfo *changes = pipeline->pDynamicState;
        for (uint32_t i = 0; changes && i < changes->dynamicStateCount; i++)
            if (changes->pDynamicStates[i] == VK_DYNAMIC_STATE_RASTERIZER_DISCARD_ENABLE) return 1;
        return !pipeline->pRasterizationState || !pipeline->pRasterizationState->rasterizerDiscardEnable;
    }
    default: return 1;
    }
}

/* Handles that Vulkan does not look at may be anything. `copy` is what the message gets. */
static void forget_unused(const struct shape *s, void *copy) {
    switch (s->stype) {
    case VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO: {
        VkGraphicsPipelineCreateInfo *c = copy;
        if (!(c->flags & VK_PIPELINE_CREATE_DERIVATIVE_BIT)) c->basePipelineHandle = 0;
        break;
    }
    case VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO: {
        VkComputePipelineCreateInfo *c = copy;
        if (!(c->flags & VK_PIPELINE_CREATE_DERIVATIVE_BIT)) c->basePipelineHandle = 0;
        break;
    }
    case VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO: {
        VkRenderingAttachmentInfo *c = copy;
        if (!c->resolveMode) c->resolveImageView = 0;
        break;
    }
    case VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO: {
        VkFramebufferCreateInfo *c = copy;
        if (c->flags & VK_FRAMEBUFFER_CREATE_IMAGELESS_BIT) c->pAttachments = 0;
        break;
    }
    default: break;
    }
}

static void note(struct packer *p, void *to, const void *from, size_t size, const struct shape *shape) {
    if (p->givens == MOST_GIVEN) { p->broken = 1; return; }
    p->given[p->givens++] = (struct given){to, from, size, shape};
    p->back += ROUND8(size);
}

/* `from` is the structure of the program, and `copy` the same in the message. */
static void pack(struct packer *p, const struct shape *s, const void *from, uint8_t *copy, int depth) {
    forget_unused(s, copy);
    for (uint32_t i = 0; i < s->fields && !p->full && !p->broken; i++) {
        const struct field *f = &fields[s->first + i];
        uint64_t *place = (uint64_t *)(copy + f->at);
        if (f->kind == HANDLE) {
            for (uint32_t k = 0; k < f->size; k++) place[k] = number_of(place[k]);
            continue;
        }
        if (f->kind == INSIDE) {
            const struct shape *inner = &shapes[f->type];
            for (uint32_t k = 0; k < f->size; k++)
                pack(p, inner, (const char *)from + f->at + k * inner->size, copy + f->at + k * inner->size, depth);
            continue;
        }
        const void *there = *(const void *const *)place;
        *place = 0;
        if (!there || f->kind == DROP) continue;
        if (depth == MOST_DEPTH) { p->broken = 1; continue; }
        if (f->kind == CHAIN) {
            /* What is not known stays out. */
            const struct shape *next = 0;
            while (there && !(next = chained(*(const int32_t *)there))) there = ((const void *const *)there)[1];
            uint8_t *to = there ? take_room(p, next->size) : 0;
            if (!to) continue;
            memcpy(to, there, next->size);
            *place = 1;
            /* Filled in if the first structure is: that one was noted last. */
            if (p->givens && p->given[p->givens - 1].shape && p->given[p->givens - 1].from == from)
                note(p, (void *)there, there, next->size, next);
            pack(p, next, there, to, depth + 1);
            continue;
        }
        if (!wanted(f, from)) continue;
        int64_t count = count_of(f, from);
        if (count < 0 || count > 1 << 28) { p->broken |= count >= 0; continue; }
        if (f->kind == TEXT) count = (int64_t)strlen(there) + 1;
        if (!count) continue;
        uint64_t element = f->kind == TEXTS ? 8 : f->kind == TEXT ? 1 : f->size;
        uint8_t *to = take_room(p, (uint64_t)count * element);
        if (!to) continue;
        *place = 1;
        if (f->kind == TEXTS) {
            for (int64_t k = 0; k < count; k++) {
                const char *text = ((const char *const *)there)[k];
                size_t size = strlen(text) + 1;
                uint8_t *part = take_room(p, size);
                if (!part) return;
                memcpy(part, text, size);
                ((uint64_t *)to)[k] = 1;
            }
            continue;
        }
        if (f->kind == HANDLES && f->given) {
            if (p->made == MOST_GIVEN) { p->broken = 1; continue; }
            uint64_t *handles = (uint64_t *)there;
            p->handles[p->made] = handles, p->counts[p->made++] = (uint32_t)count;
            for (int64_t k = 0; k < count; k++) {
                struct object *o = new_object(f->type);
                handles[k] = (uint64_t)(uintptr_t)o;
                ((uint64_t *)to)[k] = o ? o->number : 0;
                p->broken |= !o;
            }
            continue;
        }
        memcpy(to, there, (size_t)count * element);
        if (f->kind == TEXT) continue;
        if (f->kind == HANDLES) {
            for (int64_t k = 0; k < count; k++) ((uint64_t *)to)[k] = number_of(((uint64_t *)to)[k]);
        } else if (f->kind == PLAIN) {
            if (f->given) note(p, (void *)there, there, (size_t)count * element, 0);
        } else {
            const struct shape *inner = &shapes[f->type];
            for (int64_t k = 0; k < count; k++) {
                const char *one = (const char *)there + k * inner->size;
                uint8_t *copied = to + k * inner->size;
                if (f->when == WHEN_IMAGE) {
                    int32_t type = ((const VkWriteDescriptorSet *)from)->descriptorType;
                    if (type == VK_DESCRIPTOR_TYPE_SAMPLER) ((VkDescriptorImageInfo *)copied)->imageView = 0;
                    else if (type != VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER) ((VkDescriptorImageInfo *)copied)->sampler = 0;
                }
                if (f->given) note(p, (void *)one, one, inner->size, inner);
                pack(p, inner, one, copied, depth + 1);
            }
        }
    }
}

static int make_room(size_t size) {
    if (size <= room) return 1;
    uint8_t *more = size <= MOST_MESSAGE ? realloc(out, size) : 0;
    if (more) out = more, room = size;
    return more != 0;
}

/* Sends what was collected. With `back` the last message has an answer of so many bytes. */
static int flush(size_t back) {
    if (back > answer_room) {
        uint8_t *more = realloc(answer, back);
        if (!more) return 0;
        answer = more, answer_room = back;
    }
    if (works > 0 && (used || back) && !delta_vulkan_say(out, (uint32_t)used, answer, (uint32_t)back)) works = -2;
    used = 0;
    return works > 0;
}

/* Gives back the handles of a call that did not work. */
static void undo(struct packer *p) {
    for (uint32_t i = 0; i < p->made; i++)
        for (uint32_t k = 0; k < p->counts[i]; k++) {
            drop_locked(OBJECT(p->handles[i][k]));
            p->handles[i][k] = 0;
        }
    p->made = 0;
}

static int64_t ask_locked(uint32_t command, const void *args, int gives, uint32_t region) {
    static struct packer p; /* large */
    const struct shape *s = shape_of(command);
    if (works <= 0) return VK_ERROR_DEVICE_LOST;
    for (;;) {
        p.at = out + used, p.end = out + room;
        p.full = p.broken = 0, p.givens = p.made = 0, p.back = sizeof(struct back);
        struct head *head = (struct head *)take_room(&p, sizeof *head);
        uint8_t *copy = head ? take_room(&p, s->size) : 0;
        if (copy) {
            memcpy(copy, args, s->size);
            pack(&p, s, args, copy, 0);
        }
        if (p.broken || (gives && p.back > MOST_ANSWER)) return undo(&p), VK_ERROR_OUT_OF_HOST_MEMORY;
        if (!p.full) {
            *head = (struct head){(uint32_t)(p.at - (uint8_t *)head), command, gives ? (uint32_t)p.back : 0, region};
            break;
        }
        undo(&p);
        if (used) flush(0);
        else if (!make_room(room * 2)) return VK_ERROR_OUT_OF_HOST_MEMORY;
    }
    used = (size_t)(p.at - out);
    if (!gives) return VK_SUCCESS;
    const struct back *back = (const struct back *)answer;
    if (!flush(p.back) || !(back = (const struct back *)answer)->good) return undo(&p), VK_ERROR_DEVICE_LOST;
    const uint8_t *from = answer + sizeof *back;
    for (uint32_t i = 0; i < p.givens; i++) {
        struct given *g = &p.given[i];
        if (g->shape) {
            /* Pointers stay as they are. */
            uint64_t kept[8];
            uint32_t n = 0;
            for (uint32_t k = 0; k < g->shape->fields && n < 8; k++) {
                const struct field *f = &fields[g->shape->first + k];
                if (f->kind > INSIDE) memcpy(&kept[n++], (char *)g->to + f->at, 8);
            }
            memcpy(g->to, from, g->size);
            n = 0;
            for (uint32_t k = 0; k < g->shape->fields && n < 8; k++) {
                const struct field *f = &fields[g->shape->first + k];
                if (f->kind > INSIDE) memcpy((char *)g->to + f->at, &kept[n++], 8);
            }
        } else {
            memcpy(g->to, from, g->size);
        }
        from += ROUND8(g->size);
    }
    int64_t result = back->result;
    if (p.made && (int32_t)result) undo(&p);
    return result;
}

int64_t ask(uint32_t command, const void *args, int gives) {
    pthread_mutex_lock(&lock);
    int64_t result = ask_locked(command, args, gives, 0);
    pthread_mutex_unlock(&lock);
    return result;
}

/* The first call of the program. */
static int begin(void) {
    pthread_mutex_lock(&lock);
    if (!works) {
        works = -1;
        if (make_room(256 << 10) && delta_vulkan_open()) {
            works = 1;
            *(struct head *)out = (struct head){sizeof(struct head), HELLO, sizeof(struct back), 0};
            used = sizeof(struct head);
            if (!flush(sizeof(struct back)) || ((struct back *)answer)->result != PACK_SUM) works = -1;
        }
    }
    int fine = works > 0;
    pthread_mutex_unlock(&lock);
    return fine;
}

#include "stubs.h"

/* ------------------------------------------------------------------ instances and devices */

static const char *const instance_extensions[] = {
    "VK_KHR_surface", "VK_KHR_xcb_surface", "VK_KHR_xlib_surface", "VK_KHR_wayland_surface",
    "VK_KHR_get_surface_capabilities2", "VK_KHR_get_physical_device_properties2", "VK_KHR_device_group_creation",
    "VK_KHR_external_memory_capabilities", "VK_KHR_external_semaphore_capabilities",
    "VK_KHR_external_fence_capabilities",
};
/* Those that this driver does itself, and the others that it can hand on. */
static const char *const own_extensions[] = {"VK_KHR_swapchain", "VK_KHR_incremental_present"};
static const char *const known_extensions[] = {KNOWN_EXTENSIONS};
#define COUNT(a) ((uint32_t)(sizeof(a) / sizeof *(a)))

static int listed(const char *name, const char *const *list, uint32_t count) {
    for (uint32_t i = 0; i < count; i++)
        if (!strcmp(name, list[i])) return 1;
    return 0;
}

static VkResult list_names(const char *const *names, uint32_t total, uint32_t *count, VkExtensionProperties *to) {
    uint32_t most = *count;
    *count = !to || total < most ? total : most;
    for (uint32_t i = 0; to && i < *count; i++) {
        memset(&to[i], 0, sizeof to[i]);
        memcpy(to[i].extensionName, names[i], strlen(names[i]) + 1);
        to[i].specVersion = 1;
    }
    return to && *count < total ? VK_INCOMPLETE : VK_SUCCESS;
}

static VkResult vkEnumerateInstanceExtensionProperties(const char *layer, uint32_t *count, VkExtensionProperties *to) {
    if (layer) return VK_ERROR_LAYER_NOT_PRESENT;
    return list_names(instance_extensions, COUNT(instance_extensions), count, to);
}

static VkResult vkEnumerateInstanceLayerProperties(uint32_t *count, VkLayerProperties *to) {
    (void)to;
    *count = 0;
    return VK_SUCCESS;
}

static VkResult vkEnumerateDeviceLayerProperties(VkPhysicalDevice device, uint32_t *count, VkLayerProperties *to) {
    (void)device, (void)to;
    *count = 0;
    return VK_SUCCESS;
}

static VkResult vkEnumerateInstanceVersion(uint32_t *version) {
    *version = VERSION;
    return VK_SUCCESS;
}

static VkResult vkCreateInstance(const VkInstanceCreateInfo *info, const VkAllocationCallbacks *a, VkInstance *to) {
    if (!begin()) return VK_ERROR_INCOMPATIBLE_DRIVER;
    for (uint32_t i = 0; i < info->enabledExtensionCount; i++)
        if (!listed(info->ppEnabledExtensionNames[i], instance_extensions, COUNT(instance_extensions)))
            return VK_ERROR_EXTENSION_NOT_PRESENT;
    /* Extensions and layers end here. */
    VkInstanceCreateInfo plain = {.sType = info->sType, .pApplicationInfo = info->pApplicationInfo};
    return auto_vkCreateInstance(&plain, a, to);
}

static void vkDestroyInstance(VkInstance instance, const VkAllocationCallbacks *a) {
    if (!instance) return;
    auto_vkDestroyInstance(instance, a);
    pthread_mutex_lock(&lock);
    flush(0);
    pthread_mutex_unlock(&lock);
}

static struct device *about(struct object *physical) {
    pthread_mutex_lock(&lock);
    struct device *d = physical->more;
    if (!d && (d = calloc(1, sizeof *d))) {
        args_vkGetPhysicalDeviceMemoryProperties args = {(VkPhysicalDevice)physical, &d->memory};
        ask_locked(C_vkGetPhysicalDeviceMemoryProperties, &args, 1, 0);
        physical->more = d;
    }
    pthread_mutex_unlock(&lock);
    return d;
}

static VkResult vkEnumeratePhysicalDevices(VkInstance instance, uint32_t *count, VkPhysicalDevice *to) {
    struct object *i = OBJECT(instance);
    if (!i->children) {
        uint32_t one = 1;
        VkPhysicalDevice device = 0;
        VkResult result = auto_vkEnumeratePhysicalDevices(instance, &one, &device);
        if (result || !device) return result ? result : VK_ERROR_INITIALIZATION_FAILED;
        pthread_mutex_lock(&lock);
        adopt(i, OBJECT(device));
        pthread_mutex_unlock(&lock);
        about(OBJECT(device));
    }
    if (to && !*count) return VK_INCOMPLETE;
    *count = 1;
    if (to) *to = (VkPhysicalDevice)i->children;
    return VK_SUCCESS;
}

static VkResult vkEnumeratePhysicalDeviceGroups(VkInstance instance, uint32_t *count, VkPhysicalDeviceGroupProperties *to) {
    if (to && !*count) return VK_INCOMPLETE;
    *count = 1;
    if (!to) return VK_SUCCESS;
    to->physicalDeviceCount = 1;
    to->subsetAllocation = 0;
    return vkEnumeratePhysicalDevices(instance, count, to->physicalDevices);
}

static VkResult vkEnumerateDeviceExtensionProperties(VkPhysicalDevice device, const char *layer, uint32_t *count,
                                                     VkExtensionProperties *to) {
    if (layer) return VK_ERROR_LAYER_NOT_PRESENT;
    struct device *d = about(OBJECT(device));
    if (!d) return VK_ERROR_OUT_OF_HOST_MEMORY;
    if (!d->names) {
        uint32_t most = 512, n = 0;
        VkExtensionProperties *all = calloc(most, sizeof *all);
        if (!all) return VK_ERROR_OUT_OF_HOST_MEMORY;
        VkResult result = auto_vkEnumerateDeviceExtensionProperties(device, 0, &most, all);
        if (result >= 0 && !d->names) {
            for (uint32_t i = 0; i < COUNT(own_extensions); i++) d->extensions[n++] = own_extensions[i];
            for (uint32_t i = 0; i < COUNT(known_extensions); i++)
                for (uint32_t k = 0; k < most && n < COUNT(d->extensions); k++)
                    if (!strcmp(known_extensions[i], all[k].extensionName)) d->extensions[n++] = known_extensions[i];
            d->names = n;
        }
        free(all);
        if (result < 0) return result;
    }
    return list_names(d->extensions, d->names, count, to);
}

static void vkGetPhysicalDeviceProperties(VkPhysicalDevice device, VkPhysicalDeviceProperties *to) {
    auto_vkGetPhysicalDeviceProperties(device, to);
    if (to->apiVersion > VERSION) to->apiVersion = VERSION;
    to->limits.minMemoryMapAlignment = PAGE;
}

static void vkGetPhysicalDeviceProperties2(VkPhysicalDevice device, VkPhysicalDeviceProperties2 *to) {
    auto_vkGetPhysicalDeviceProperties2(device, to);
    if (to->properties.apiVersion > VERSION) to->properties.apiVersion = VERSION;
    to->properties.limits.minMemoryMapAlignment = PAGE;
}

static void vkGetPhysicalDeviceMemoryProperties(VkPhysicalDevice device, VkPhysicalDeviceMemoryProperties *to) {
    struct device *d = about(OBJECT(device));
    if (d) *to = d->memory;
}

static void vkGetPhysicalDeviceMemoryProperties2(VkPhysicalDevice device, VkPhysicalDeviceMemoryProperties2 *to) {
    auto_vkGetPhysicalDeviceMemoryProperties2(device, to);
}

static VkResult vkGetPhysicalDeviceToolProperties(VkPhysicalDevice device, uint32_t *count, VkPhysicalDeviceToolProperties *to) {
    (void)device, (void)to;
    *count = 0;
    return VK_SUCCESS;
}

/* Nothing goes to other programs. */
static void vkGetPhysicalDeviceExternalBufferProperties(VkPhysicalDevice device, const VkPhysicalDeviceExternalBufferInfo *info,
                                                        VkExternalBufferProperties *to) {
    (void)device, (void)info;
    memset(&to->externalMemoryProperties, 0, sizeof to->externalMemoryProperties);
}
static void vkGetPhysicalDeviceExternalFenceProperties(VkPhysicalDevice device, const VkPhysicalDeviceExternalFenceInfo *info,
                                                       VkExternalFenceProperties *to) {
    (void)device, (void)info;
    to->exportFromImportedHandleTypes = to->compatibleHandleTypes = to->externalFenceFeatures = 0;
}
static void vkGetPhysicalDeviceExternalSemaphoreProperties(VkPhysicalDevice device, const VkPhysicalDeviceExternalSemaphoreInfo *info,
                                                           VkExternalSemaphoreProperties *to) {
    (void)device, (void)info;
    to->exportFromImportedHandleTypes = to->compatibleHandleTypes = to->externalSemaphoreFeatures = 0;
}

static VkResult vkCreateDevice(VkPhysicalDevice physical, const VkDeviceCreateInfo *info, const VkAllocationCallbacks *a,
                               VkDevice *to) {
    VkDeviceCreateInfo plain = *info;
    uint32_t total = 0, n = 0;
    vkEnumerateDeviceExtensionProperties(physical, 0, &total, 0);
    struct device *d = about(OBJECT(physical));
    const char **names = calloc(info->enabledExtensionCount + 1, sizeof *names);
    struct device *own = calloc(1, sizeof *own);
    if (!names || !own || !d) return free(names), free(own), VK_ERROR_OUT_OF_HOST_MEMORY;
    for (uint32_t i = 0; i < info->enabledExtensionCount; i++) {
        const char *name = info->ppEnabledExtensionNames[i];
        if (!listed(name, d->extensions, d->names)) return free(names), free(own), VK_ERROR_EXTENSION_NOT_PRESENT;
        if (!listed(name, own_extensions, COUNT(own_extensions))) names[n++] = name;
    }
    plain.enabledLayerCount = 0;
    plain.ppEnabledExtensionNames = names, plain.enabledExtensionCount = n;
    VkResult result = auto_vkCreateDevice(physical, &plain, a, to);
    free(names);
    if (result) return free(own), result;
    own->memory = d->memory;
    OBJECT(*to)->more = own;
    return VK_SUCCESS;
}

static void vkGetDeviceQueue2(VkDevice device, const VkDeviceQueueInfo2 *info, VkQueue *to) {
    struct object *d = OBJECT(device);
    struct device *own = d->more;
    pthread_mutex_lock(&lock);
    struct object *q = own->queues;
    while (q && (q->a != info->queueFamilyIndex || q->b != info->queueIndex)) q = q->next;
    if (!q) {
        VkQueue made = 0;
        args_vkGetDeviceQueue args = {device, info->queueFamilyIndex, info->queueIndex, &made};
        ask_locked(C_vkGetDeviceQueue, &args, 0, 0);
        if ((q = OBJECT(made))) {
            q->a = info->queueFamilyIndex, q->b = info->queueIndex;
            q->device = d, q->next = own->queues;
            own->queues = q;
        }
    }
    pthread_mutex_unlock(&lock);
    *to = (VkQueue)q;
}

static void vkGetDeviceQueue(VkDevice device, uint32_t family, uint32_t index, VkQueue *to) {
    VkDeviceQueueInfo2 info = {.queueFamilyIndex = family, .queueIndex = index};
    vkGetDeviceQueue2(device, &info, to);
}

/* ------------------------------------------------------------------ memory */

/* Memory that the app sees too, and the free parts of it in the order of their addresses. */
struct hole { struct hole *next; uint64_t at, size; };
static struct arena { uint8_t *start; uint64_t size; struct hole *holes; } arenas[MOST_ARENAS];

static uint8_t *take_arena(uint64_t size, uint32_t *which, uint64_t *at) {
    for (uint32_t i = 0; i < MOST_ARENAS; i++) {
        struct arena *a = &arenas[i];
        if (!a->start) {
            if (size > MOST_ARENA) return 0;
            uint64_t all = size > ARENA ? size : ARENA;
            struct hole *hole = calloc(1, sizeof *hole);
            if (hole) a->start = delta_vulkan_arena(i, (uint32_t)all);
            if (!a->start && hole && all > size) a->start = delta_vulkan_arena(i, (uint32_t)(all = size));
            if (!a->start) return free(hole), (uint8_t *)0;
            hole->size = a->size = all;
            a->holes = hole;
        }
        for (struct hole **h = &a->holes; *h; h = &(*h)->next) {
            if ((*h)->size < size) continue;
            *which = i, *at = (*h)->at;
            (*h)->at += size, (*h)->size -= size;
            if (!(*h)->size) {
                struct hole *old = *h;
                *h = old->next;
                free(old);
            }
            return a->start + *at;
        }
    }
    return 0;
}

static void give_arena(uint32_t which, uint64_t at, uint64_t size) {
    struct hole **h = &arenas[which].holes, *before = 0;
    while (*h && (*h)->at < at) before = *h, h = &(*h)->next;
    if (before && before->at + before->size == at) {
        before->size += size;
    } else {
        struct hole *hole = calloc(1, sizeof *hole);
        if (!hole) return;
        hole->at = at, hole->size = size, hole->next = *h;
        *h = before = hole;
    }
    struct hole *after = before->next;
    if (after && before->at + before->size == after->at) {
        before->size += after->size, before->next = after->next;
        free(after);
    }
}

static struct memory *memories; /* all that have a copy here */
/* Each time that work goes to a queue has a number. */
static uint64_t submitted;

static void copy_part(struct memory *m, uint64_t at, uint64_t size, uint32_t how) {
    if (at >= m->size) return;
    if (size > m->size - at) size = m->size - at;
    /* Whole words, and no more than the memory has. */
    size += at & 3, at &= ~3ull;
    delta_vulkan_copy(how, m->region, at, m->arena, m->place + at, size);
}

/* What the program has written goes to the app, before the graphics processor needs it. */
static void copy_out(void) {
    for (struct memory *m = memories; m; m = m->next)
        if (m->mapped || m->unmapped) {
            copy_part(m, 0, m->size, 0);
            m->unmapped = 0;
        }
}

/* What the graphics processor has written comes to the program. `done`: work up to this number has
 * ended, or 0 if that is not known. */
static void copy_in(uint64_t done) {
    int copied = 0;
    for (struct memory *m = memories; m; m = m->next) {
        if (!m->mapped || !m->written || (done && m->seen >= done)) continue;
        if (done) m->seen = done;
        copy_part(m, 0, m->size, COPY_BACK);
        copied = 1;
    }
    if (copied && !delta_vulkan_wait()) works = -2;
}

static uint32_t next_region, *free_regions, free_region_count;

static VkResult vkAllocateMemory(VkDevice device, const VkMemoryAllocateInfo *info, const VkAllocationCallbacks *a,
                                 VkDeviceMemory *to) {
    struct device *d = OBJECT(device)->more;
    struct memory *m = calloc(1, sizeof *m);
    if (!m) return VK_ERROR_OUT_OF_HOST_MEMORY;
    if (info->memoryTypeIndex >= d->memory.memoryTypeCount) return free(m), VK_ERROR_UNKNOWN;
    uint32_t flags = d->memory.memoryTypes[info->memoryTypeIndex].propertyFlags;
    m->size = info->allocationSize;
    pthread_mutex_lock(&lock);
    if (flags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT) {
        m->region = free_region_count ? free_regions[--free_region_count] : ++next_region;
        flush(0);
        if (!delta_vulkan_region(m->region, m->size)) works = -2;
    }
    args_vkAllocateMemory args = {device, info, a, to};
    VkResult result = (VkResult)ask_locked(C_vkAllocateMemory, &args, 1, m->region);
    if (result) {
        if (m->region) delta_vulkan_region(m->region, 0);
        free(m);
    } else {
        OBJECT(*to)->more = m;
    }
    pthread_mutex_unlock(&lock);
    return result;
}

static void vkFreeMemory(VkDevice device, VkDeviceMemory memory, const VkAllocationCallbacks *a) {
    if (!memory) return;
    struct memory *m = OBJECT(memory)->more;
    args_vkFreeMemory args = {device, memory, a};
    pthread_mutex_lock(&lock);
    ask_locked(C_vkFreeMemory, &args, 0, 0);
    if (m->region) {
        flush(0);
        delta_vulkan_region(m->region, 0);
        if (free_region_count % 256 == 0) {
            uint32_t *more = realloc(free_regions, (free_region_count + 256) * sizeof *more);
            if (more) free_regions = more;
        }
        if (free_regions) free_regions[free_region_count++] = m->region;
    }
    if (m->here) {
        struct memory **at = &memories;
        while (*at != m) at = &(*at)->next;
        *at = m->next;
        give_arena(m->arena, m->place, PAGE_UP(m->size));
    }
    drop_locked(OBJECT(memory));
    pthread_mutex_unlock(&lock);
}

static VkResult vkMapMemory(VkDevice device, VkDeviceMemory memory, VkDeviceSize at, VkDeviceSize size, VkMemoryMapFlags flags,
                            void **to) {
    (void)device, (void)size, (void)flags;
    struct memory *m = OBJECT(memory)->more;
    VkResult result = VK_SUCCESS;
    pthread_mutex_lock(&lock);
    if (!m->region) {
        result = VK_ERROR_MEMORY_MAP_FAILED;
    } else if (!m->here) {
        flush(0);
        if ((m->here = take_arena(PAGE_UP(m->size), &m->arena, &m->place))) {
            copy_part(m, 0, m->size, COPY_BACK | COPY_ALL);
            if (!delta_vulkan_wait()) works = -2;
            m->next = memories, memories = m;
        } else {
            result = VK_ERROR_MEMORY_MAP_FAILED;
        }
    } else if (m->written) {
        copy_part(m, 0, m->size, COPY_BACK);
        if (!delta_vulkan_wait()) works = -2;
    }
    if (!result) m->mapped = 1, *to = m->here + at;
    pthread_mutex_unlock(&lock);
    return result;
}

static void vkUnmapMemory(VkDevice device, VkDeviceMemory memory) {
    (void)device;
    struct memory *m = OBJECT(memory)->more;
    pthread_mutex_lock(&lock);
    m->mapped = 0, m->unmapped = 1;
    pthread_mutex_unlock(&lock);
}

static VkResult copy_ranges(uint32_t count, const VkMappedMemoryRange *ranges, uint32_t how) {
    pthread_mutex_lock(&lock);
    for (uint32_t i = 0; i < count; i++) {
        struct memory *m = OBJECT(ranges[i].memory)->more;
        if (m->here) copy_part(m, ranges[i].offset, ranges[i].size, how);
    }
    if (how && !delta_vulkan_wait()) works = -2;
    pthread_mutex_unlock(&lock);
    return VK_SUCCESS;
}

static VkResult vkFlushMappedMemoryRanges(VkDevice device, uint32_t count, const VkMappedMemoryRange *ranges) {
    (void)device;
    return copy_ranges(count, ranges, 0);
}

static VkResult vkInvalidateMappedMemoryRanges(VkDevice device, uint32_t count, const VkMappedMemoryRange *ranges) {
    (void)device;
    return copy_ranges(count, ranges, COPY_BACK);
}

/* Whether the graphics processor may write into memory depends on what lies there. */
static VkResult vkCreateBuffer(VkDevice device, const VkBufferCreateInfo *info, const VkAllocationCallbacks *a, VkBuffer *to) {
    VkResult result = auto_vkCreateBuffer(device, info, a, to);
    const VkBufferUsageFlags reads = VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_UNIFORM_TEXEL_BUFFER_BIT |
                                     VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT | VK_BUFFER_USAGE_INDEX_BUFFER_BIT |
                                     VK_BUFFER_USAGE_VERTEX_BUFFER_BIT | VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT;
    if (!result) OBJECT(*to)->a = (info->usage & ~reads) != 0 || info->pNext;
    return result;
}

static VkResult vkBindBufferMemory(VkDevice device, VkBuffer buffer, VkDeviceMemory memory, VkDeviceSize at) {
    if (OBJECT(buffer)->a) ((struct memory *)OBJECT(memory)->more)->written = 1;
    return auto_vkBindBufferMemory(device, buffer, memory, at);
}

static VkResult vkBindBufferMemory2(VkDevice device, uint32_t count, const VkBindBufferMemoryInfo *infos) {
    for (uint32_t i = 0; i < count; i++)
        if (OBJECT(infos[i].buffer)->a) ((struct memory *)OBJECT(infos[i].memory)->more)->written = 1;
    return auto_vkBindBufferMemory2(device, count, infos);
}

static VkResult vkBindImageMemory(VkDevice device, VkImage image, VkDeviceMemory memory, VkDeviceSize at) {
    ((struct memory *)OBJECT(memory)->more)->written = 1;
    return auto_vkBindImageMemory(device, image, memory, at);
}

static VkResult vkBindImageMemory2(VkDevice device, uint32_t count, const VkBindImageMemoryInfo *infos) {
    for (uint32_t i = 0; i < count; i++) {
        if (infos[i].memory) ((struct memory *)OBJECT(infos[i].memory)->more)->written = 1;
        /* Pictures of a window come with their memory. */
        for (const VkBaseInStructure *s = infos[i].pNext; s; s = s->pNext)
            if (s->sType == VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR) return VK_ERROR_UNKNOWN;
    }
    return auto_vkBindImageMemory2(device, count, infos);
}

/* ------------------------------------------------------------------ work */

static VkResult submit(uint32_t command, const void *args, VkFence fence) {
    pthread_mutex_lock(&lock);
    copy_out();
    VkResult result = (VkResult)ask_locked(command, args, 0, 0);
    flush(0);
    submitted++;
    if (fence) OBJECT(fence)->submitted = submitted;
    if (works < 0) result = VK_ERROR_DEVICE_LOST;
    pthread_mutex_unlock(&lock);
    return result;
}

static VkResult vkQueueSubmit(VkQueue queue, uint32_t count, const VkSubmitInfo *infos, VkFence fence) {
    args_vkQueueSubmit args = {queue, count, infos, fence};
    return submit(C_vkQueueSubmit, &args, fence);
}

static VkResult vkQueueSubmit2(VkQueue queue, uint32_t count, const VkSubmitInfo2 *infos, VkFence fence) {
    args_vkQueueSubmit2 args = {queue, count, infos, fence};
    return submit(C_vkQueueSubmit2, &args, fence);
}

static VkResult vkSetEvent(VkDevice device, VkEvent event) {
    args_vkSetEvent args = {device, event};
    return submit(C_vkSetEvent, &args, 0);
}

static VkResult vkSignalSemaphore(VkDevice device, const VkSemaphoreSignalInfo *info) {
    args_vkSignalSemaphore args = {device, info};
    return submit(C_vkSignalSemaphore, &args, 0);
}

/* A call that gives its result when work has ended. */
static VkResult ended(uint32_t command, const void *args, uint64_t done) {
    pthread_mutex_lock(&lock);
    VkResult result = (VkResult)ask_locked(command, args, 1, 0);
    if (!result) copy_in(done);
    pthread_mutex_unlock(&lock);
    return result;
}

static VkResult vkQueueWaitIdle(VkQueue queue) {
    args_vkQueueWaitIdle args = {queue};
    return ended(C_vkQueueWaitIdle, &args, 0);
}

static VkResult vkDeviceWaitIdle(VkDevice device) {
    args_vkDeviceWaitIdle args = {device};
    return ended(C_vkDeviceWaitIdle, &args, submitted);
}

static VkResult vkGetFenceStatus(VkDevice device, VkFence fence) {
    args_vkGetFenceStatus args = {device, fence};
    return ended(C_vkGetFenceStatus, &args, OBJECT(fence)->submitted);
}

static VkResult vkGetEventStatus(VkDevice device, VkEvent event) {
    args_vkGetEventStatus args = {device, event};
    pthread_mutex_lock(&lock);
    VkResult result = (VkResult)ask_locked(C_vkGetEventStatus, &args, 1, 0);
    if (result == VK_EVENT_SET) copy_in(0);
    pthread_mutex_unlock(&lock);
    return result;
}

static uint64_t nanoseconds(void) {
    struct { long s, ns; } t;
    clock_gettime(STEADY_CLOCK, &t);
    return (uint64_t)t.s * 1000000000 + (uint64_t)t.ns;
}

/* Waits in parts, because another thread may have to give the work first. `limit` is a part of `args`. */
static VkResult wait_for(uint32_t command, const void *args, uint64_t *limit, uint64_t done) {
    enum { PART = 2000000 };
    uint64_t whole = *limit, start = nanoseconds();
    for (;;) {
        uint64_t gone = nanoseconds() - start, left = gone < whole ? whole - gone : 0;
        *limit = left < PART ? left : PART;
        VkResult result = ended(command, args, done);
        if (result != VK_TIMEOUT || !left) return result;
        sched_yield();
    }
}

static VkResult vkWaitForFences(VkDevice device, uint32_t count, const VkFence *fences, VkBool32 all, uint64_t limit) {
    args_vkWaitForFences args = {device, count, fences, all, limit};
    uint64_t done = ~0ull;
    for (uint32_t i = 0; i < count; i++) {
        uint64_t one = OBJECT(fences[i])->submitted;
        /* With `all` the newest, otherwise one of them. */
        if (!i || (all ? one > done : one < done)) done = one;
    }
    return wait_for(C_vkWaitForFences, &args, &args.timeout, count == 1 || all ? done : 0);
}

static VkResult vkWaitSemaphores(VkDevice device, const VkSemaphoreWaitInfo *info, uint64_t limit) {
    args_vkWaitSemaphores args = {device, info, limit};
    return wait_for(C_vkWaitSemaphores, &args, &args.timeout, 0);
}

static VkResult vkGetSemaphoreCounterValue(VkDevice device, VkSemaphore semaphore, uint64_t *to) {
    args_vkGetSemaphoreCounterValue args = {device, semaphore, to};
    struct object *o = OBJECT(semaphore);
    pthread_mutex_lock(&lock);
    VkResult result = (VkResult)ask_locked(C_vkGetSemaphoreCounterValue, &args, 1, 0);
    if (!result && *to != o->submitted) o->submitted = *to, copy_in(0);
    pthread_mutex_unlock(&lock);
    return result;
}

/* ------------------------------------------------------------------ pools */

static void adopt_all(struct object *pool, const void *handles, uint32_t count) {
    pthread_mutex_lock(&lock);
    for (uint32_t i = 0; i < count; i++) adopt(pool, OBJECT(((const uint64_t *)handles)[i]));
    pthread_mutex_unlock(&lock);
}

static void drop_all(const void *handles, uint32_t count) {
    pthread_mutex_lock(&lock);
    for (uint32_t i = 0; i < count; i++) drop_locked(OBJECT(((const uint64_t *)handles)[i]));
    pthread_mutex_unlock(&lock);
}

static VkResult vkAllocateCommandBuffers(VkDevice device, const VkCommandBufferAllocateInfo *info, VkCommandBuffer *to) {
    VkResult result = auto_vkAllocateCommandBuffers(device, info, to);
    if (result) return result;
    for (uint32_t i = 0; i < info->commandBufferCount; i++) OBJECT(to[i])->a = (uint32_t)info->level;
    adopt_all(OBJECT(info->commandPool), to, info->commandBufferCount);
    return VK_SUCCESS;
}

static void vkFreeCommandBuffers(VkDevice device, VkCommandPool pool, uint32_t count, const VkCommandBuffer *buffers) {
    auto_vkFreeCommandBuffers(device, pool, count, buffers);
    drop_all(buffers, count);
}

static void vkDestroyCommandPool(VkDevice device, VkCommandPool pool, const VkAllocationCallbacks *a) {
    auto_vkDestroyCommandPool(device, pool, a);
}

static VkResult vkBeginCommandBuffer(VkCommandBuffer buffer, const VkCommandBufferBeginInfo *info) {
    VkCommandBufferBeginInfo plain = *info;
    VkCommandBufferInheritanceInfo from;
    if (!OBJECT(buffer)->a) {
        plain.pInheritanceInfo = 0;
    } else if (plain.pInheritanceInfo) {
        from = *plain.pInheritanceInfo;
        if (!(plain.flags & VK_COMMAND_BUFFER_USAGE_RENDER_PASS_CONTINUE_BIT)) from.renderPass = from.framebuffer = 0;
        plain.pInheritanceInfo = &from;
    }
    return auto_vkBeginCommandBuffer(buffer, &plain);
}

static VkResult vkAllocateDescriptorSets(VkDevice device, const VkDescriptorSetAllocateInfo *info, VkDescriptorSet *to) {
    VkResult result = auto_vkAllocateDescriptorSets(device, info, to);
    if (!result) adopt_all(OBJECT(info->descriptorPool), to, info->descriptorSetCount);
    return result;
}

static VkResult vkFreeDescriptorSets(VkDevice device, VkDescriptorPool pool, uint32_t count, const VkDescriptorSet *sets) {
    VkResult result = auto_vkFreeDescriptorSets(device, pool, count, sets);
    drop_all(sets, count);
    return result;
}

static VkResult vkResetDescriptorPool(VkDevice device, VkDescriptorPool pool, VkDescriptorPoolResetFlags flags) {
    VkResult result = auto_vkResetDescriptorPool(device, pool, flags);
    pthread_mutex_lock(&lock);
    while (OBJECT(pool)->children) drop_locked(OBJECT(pool)->children);
    pthread_mutex_unlock(&lock);
    return result;
}

static void vkDestroyDescriptorPool(VkDevice device, VkDescriptorPool pool, const VkAllocationCallbacks *a) {
    auto_vkDestroyDescriptorPool(device, pool, a);
}

/* Templates stay here, and become usual writes. */
struct template { uint32_t count; VkDescriptorUpdateTemplateEntry entries[]; };

static VkResult vkCreateDescriptorUpdateTemplate(VkDevice device, const VkDescriptorUpdateTemplateCreateInfo *info,
                                                 const VkAllocationCallbacks *a, VkDescriptorUpdateTemplate *to) {
    (void)device, (void)a;
    size_t size = info->descriptorUpdateEntryCount * sizeof *info->pDescriptorUpdateEntries;
    struct template *t = calloc(1, sizeof *t + size);
    if (!t) return VK_ERROR_OUT_OF_HOST_MEMORY;
    t->count = info->descriptorUpdateEntryCount;
    memcpy(t->entries, info->pDescriptorUpdateEntries, size);
    *to = (uint64_t)(uintptr_t)t;
    return VK_SUCCESS;
}

static void vkDestroyDescriptorUpdateTemplate(VkDevice device, VkDescriptorUpdateTemplate t, const VkAllocationCallbacks *a) {
    (void)device, (void)a;
    free((void *)(uintptr_t)t);
}

static void vkUpdateDescriptorSetWithTemplate(VkDevice device, VkDescriptorSet set, VkDescriptorUpdateTemplate template,
                                              const void *data) {
    const struct template *t = (const void *)(uintptr_t)template;
    for (uint32_t i = 0; i < t->count; i++) {
        const VkDescriptorUpdateTemplateEntry *e = &t->entries[i];
        const char *from = (const char *)data + e->offset;
        VkWriteDescriptorSet write = {
            .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set, .dstBinding = e->dstBinding,
            .dstArrayElement = e->dstArrayElement, .descriptorCount = e->descriptorCount, .descriptorType = e->descriptorType};
        VkWriteDescriptorSetInlineUniformBlock block = {
            .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET_INLINE_UNIFORM_BLOCK, .dataSize = e->descriptorCount, .pData = from};
        size_t size = e->descriptorType == 4 || e->descriptorType == 5 ? sizeof(VkBufferView) : sizeof(VkDescriptorBufferInfo);
        if (e->descriptorType == VK_DESCRIPTOR_TYPE_INLINE_UNIFORM_BLOCK) {
            write.pNext = &block;
            auto_vkUpdateDescriptorSets(device, 1, &write, 0, 0);
            continue;
        }
        int tight = e->stride == size || e->descriptorCount == 1;
        uint32_t steps = tight ? 1 : e->descriptorCount;
        if (!tight) write.descriptorCount = 1;
        for (uint32_t k = 0; k < steps; k++, from += e->stride) {
            write.pImageInfo = (const void *)from, write.pBufferInfo = (const void *)from;
            write.pTexelBufferView = (const void *)from;
            write.dstArrayElement = e->dstArrayElement + k;
            auto_vkUpdateDescriptorSets(device, 1, &write, 0, 0);
        }
    }
}

static void vkDestroyDevice(VkDevice device, const VkAllocationCallbacks *a) {
    if (!device) return;
    struct device *own = OBJECT(device)->more;
    struct object *queues = own->queues;
    auto_vkDestroyDevice(device, a);
    pthread_mutex_lock(&lock);
    flush(0);
    while (queues) {
        struct object *next = queues->next;
        drop_locked(queues);
        queues = next;
    }
    pthread_mutex_unlock(&lock);
}

/* A part of this file: uses the functions above. */
#include "window.c"

/* ------------------------------------------------------------------ names */

static const struct name { const char *name; PFN_vkVoidFunction function; int level; } names[] = {
#define X(name, function, level) {name, (PFN_vkVoidFunction)function, level},
    STUB_NAMES(X) WINDOW_NAMES(X)
#undef X
};

static PFN_vkVoidFunction find(const char *name, int least, int most);

/* Levels: 0 without anything, 1 instances, 2 physical devices, 3 devices. */
__attribute__((visibility("default"))) PFN_vkVoidFunction vk_icdGetInstanceProcAddr(VkInstance instance, const char *name) {
    (void)instance;
    return find(name, 0, 3);
}
static PFN_vkVoidFunction vkGetDeviceProcAddr(VkDevice device, const char *name) {
    (void)device;
    return find(name, 3, 3);
}
__attribute__((visibility("default"))) PFN_vkVoidFunction vk_icdGetPhysicalDeviceProcAddr(VkInstance instance, const char *name) {
    (void)instance;
    return find(name, 2, 2);
}

static PFN_vkVoidFunction find(const char *name, int least, int most) {
    if (!strcmp(name, "vkGetInstanceProcAddr")) return least ? 0 : (PFN_vkVoidFunction)vk_icdGetInstanceProcAddr;
    if (!strcmp(name, "vkGetDeviceProcAddr")) return most < 3 ? 0 : (PFN_vkVoidFunction)vkGetDeviceProcAddr;
    for (uint32_t i = 0; i < COUNT(names); i++)
        if (names[i].level >= least && names[i].level <= most && !strcmp(names[i].name, name)) return names[i].function;
    return 0;
}

__attribute__((visibility("default"))) VkResult vk_icdNegotiateLoaderICDInterfaceVersion(uint32_t *version) {
    /* 5: the loader makes the surfaces, as the structures in window.c. */
    if (*version > 5) *version = 5;
    return *version < 2 ? VK_ERROR_INCOMPATIBLE_DRIVER : VK_SUCCESS;
}
