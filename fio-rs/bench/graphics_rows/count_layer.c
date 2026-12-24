/* A Vulkan layer that counts what a program asks of the driver: render
 * passes, copies, images alive and their memory, graphics pipelines. It
 * stands outside Fio, so it counts what is done, not what Fio says.
 *
 * Written to $GFX_COUNTS as the device is waited for or a picture presented:
 *   passes, copies: of the last picture; images, MB: alive; pipelines: made;
 *   pictures: presented.
 */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <vulkan/vk_layer.h>
#include <vulkan/vulkan.h>

#define EXPORT __attribute__((visibility("default")))
#define MAX_IMAGES 65536

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static PFN_vkGetInstanceProcAddr next_gipa;
static PFN_vkGetDeviceProcAddr next_gdpa;
static VkInstance instance;
static VkDevice device;
static struct { VkImage image; VkDeviceSize size; } images[MAX_IMAGES];
static unsigned long passes, copies, pipelines, pictures, last_passes, last_copies;

#define NEXT(name) ((PFN_##name)next_gdpa(device, #name))

static void report(void) {
    const char *path = getenv("GFX_COUNTS");
    FILE *f = path ? fopen(path, "w") : NULL;
    if (!f) return;
    unsigned long alive = 0;
    double bytes = 0;
    for (int i = 0; i < MAX_IMAGES; i++)
        if (images[i].image) { alive++; bytes += (double)images[i].size; }
    fprintf(f, "%lu %lu %lu %.2f %lu %lu\n", last_passes, last_copies, alive, bytes / 1048576.0, pipelines,
            pictures);
    fclose(f);
}

static VKAPI_ATTR void VKAPI_CALL c_BeginRenderPass(VkCommandBuffer b, const VkRenderPassBeginInfo *i, VkSubpassContents c) {
    static PFN_vkCmdBeginRenderPass next;
    if (!next) next = NEXT(vkCmdBeginRenderPass);
    __sync_fetch_and_add(&passes, 1);
    next(b, i, c);
}
static VKAPI_ATTR void VKAPI_CALL c_BeginRendering(VkCommandBuffer b, const VkRenderingInfo *i) {
    static PFN_vkCmdBeginRendering next;
    if (!next) next = NEXT(vkCmdBeginRendering);
    if (!next) next = (PFN_vkCmdBeginRendering)next_gdpa(device, "vkCmdBeginRenderingKHR");
    __sync_fetch_and_add(&passes, 1);
    next(b, i);
}
static VKAPI_ATTR void VKAPI_CALL c_CopyImage(VkCommandBuffer b, VkImage s, VkImageLayout sl, VkImage d, VkImageLayout dl, uint32_t n, const VkImageCopy *r) {
    static PFN_vkCmdCopyImage next;
    if (!next) next = NEXT(vkCmdCopyImage);
    __sync_fetch_and_add(&copies, 1);
    next(b, s, sl, d, dl, n, r);
}
static VKAPI_ATTR VkResult VKAPI_CALL c_CreateImage(VkDevice d, const VkImageCreateInfo *i, const VkAllocationCallbacks *a, VkImage *out) {
    VkResult r = NEXT(vkCreateImage)(d, i, a, out);
    if (r != VK_SUCCESS) return r;
    VkMemoryRequirements m;
    NEXT(vkGetImageMemoryRequirements)(d, *out, &m);
    pthread_mutex_lock(&lock);
    for (int k = 0; k < MAX_IMAGES; k++)
        if (!images[k].image) { images[k].image = *out; images[k].size = m.size; break; }
    pthread_mutex_unlock(&lock);
    return r;
}
static VKAPI_ATTR void VKAPI_CALL c_DestroyImage(VkDevice d, VkImage image, const VkAllocationCallbacks *a) {
    pthread_mutex_lock(&lock);
    for (int k = 0; k < MAX_IMAGES && image; k++)
        if (images[k].image == image) { images[k].image = VK_NULL_HANDLE; break; }
    pthread_mutex_unlock(&lock);
    NEXT(vkDestroyImage)(d, image, a);
}
static VKAPI_ATTR VkResult VKAPI_CALL c_CreateGraphicsPipelines(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *i, const VkAllocationCallbacks *a, VkPipeline *out) {
    __sync_fetch_and_add(&pipelines, n);
    return NEXT(vkCreateGraphicsPipelines)(d, c, n, i, a, out);
}
static VKAPI_ATTR VkResult VKAPI_CALL c_QueuePresentKHR(VkQueue q, const VkPresentInfoKHR *i) {
    static unsigned long p0, c0;
    pictures++;
    last_passes = passes - p0; last_copies = copies - c0;
    p0 = passes; c0 = copies;
    pthread_mutex_lock(&lock);
    report();
    pthread_mutex_unlock(&lock);
    return NEXT(vkQueuePresentKHR)(q, i);
}

static VKAPI_ATTR VkResult VKAPI_CALL c_CreateInstance(const VkInstanceCreateInfo *i, const VkAllocationCallbacks *a, VkInstance *out) {
    VkLayerInstanceCreateInfo *l = (VkLayerInstanceCreateInfo *)i->pNext;
    while (l && !(l->sType == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO && l->function == VK_LAYER_LINK_INFO))
        l = (VkLayerInstanceCreateInfo *)l->pNext;
    if (!l) return VK_ERROR_INITIALIZATION_FAILED;
    next_gipa = l->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    l->u.pLayerInfo = l->u.pLayerInfo->pNext;
    VkResult r = ((PFN_vkCreateInstance)next_gipa(NULL, "vkCreateInstance"))(i, a, out);
    if (r == VK_SUCCESS) instance = *out;
    return r;
}
static VKAPI_ATTR VkResult VKAPI_CALL c_CreateDevice(VkPhysicalDevice p, const VkDeviceCreateInfo *i, const VkAllocationCallbacks *a, VkDevice *out) {
    VkLayerDeviceCreateInfo *l = (VkLayerDeviceCreateInfo *)i->pNext;
    while (l && !(l->sType == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO && l->function == VK_LAYER_LINK_INFO))
        l = (VkLayerDeviceCreateInfo *)l->pNext;
    if (!l) return VK_ERROR_INITIALIZATION_FAILED;
    PFN_vkGetInstanceProcAddr gipa = l->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    next_gdpa = l->u.pLayerInfo->pfnNextGetDeviceProcAddr;
    l->u.pLayerInfo = l->u.pLayerInfo->pNext;
    VkResult r = ((PFN_vkCreateDevice)gipa(instance, "vkCreateDevice"))(p, i, a, out);
    if (r == VK_SUCCESS) device = *out;
    return r;
}

static PFN_vkVoidFunction ours(const char *n) {
#define IS(name) if (!strcmp(n, "vk" #name)) return (PFN_vkVoidFunction)c_##name
    IS(QueuePresentKHR); IS(CreateGraphicsPipelines); IS(DestroyImage); IS(CreateImage);
    if (!strcmp(n, "vkCmdBeginRenderPass")) return (PFN_vkVoidFunction)c_BeginRenderPass;
    if (!strcmp(n, "vkCmdBeginRendering") || !strcmp(n, "vkCmdBeginRenderingKHR")) return (PFN_vkVoidFunction)c_BeginRendering;
    if (!strcmp(n, "vkCmdCopyImage")) return (PFN_vkVoidFunction)c_CopyImage;
    return NULL;
}
EXPORT VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL count_GetDeviceProcAddr(VkDevice d, const char *n) {
    if (!strcmp(n, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)count_GetDeviceProcAddr;
    PFN_vkVoidFunction next = next_gdpa(d, n);
    PFN_vkVoidFunction f = ours(n);
    return f && next ? f : next;
}
EXPORT VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL count_GetInstanceProcAddr(VkInstance i, const char *n) {
    if (!strcmp(n, "vkGetInstanceProcAddr")) return (PFN_vkVoidFunction)count_GetInstanceProcAddr;
    if (!strcmp(n, "vkCreateInstance")) return (PFN_vkVoidFunction)c_CreateInstance;
    if (!strcmp(n, "vkCreateDevice")) return (PFN_vkVoidFunction)c_CreateDevice;
    if (!strcmp(n, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)count_GetDeviceProcAddr;
    PFN_vkVoidFunction f = ours(n);
    return f ? f : next_gipa(i, n);
}
EXPORT VKAPI_ATTR VkResult VKAPI_CALL vkNegotiateLoaderLayerInterfaceVersion(VkNegotiateLayerInterface *v) {
    if (v->loaderLayerInterfaceVersion > 2) v->loaderLayerInterfaceVersion = 2;
    v->pfnGetInstanceProcAddr = count_GetInstanceProcAddr;
    v->pfnGetDeviceProcAddr = count_GetDeviceProcAddr;
    v->pfnGetPhysicalDeviceProcAddr = NULL;
    return VK_SUCCESS;
}
