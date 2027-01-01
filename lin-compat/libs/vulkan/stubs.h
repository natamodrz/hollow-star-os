/* Written by tools/vulkan-tables.py from vk.xml of Khronos. Do not change it here.
 * Copyright 2015-2026 The Khronos Group Inc. SPDX-License-Identifier: Apache-2.0 OR MIT */

#define STUB __attribute__((unused)) static
STUB VkResult auto_vkCreateInstance(const VkInstanceCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkInstance* pInstance) {
    args_vkCreateInstance args = {pCreateInfo, pAllocator, pInstance};
    return (VkResult)ask(C_vkCreateInstance, &args, 1);
}
STUB void auto_vkDestroyInstance(VkInstance instance, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyInstance args = {instance, pAllocator};
    struct object *old = (struct object *)instance;
    ask(C_vkDestroyInstance, &args, 0);
    drop(old);
}
STUB VkResult auto_vkEnumeratePhysicalDevices(VkInstance instance, uint32_t* pPhysicalDeviceCount, VkPhysicalDevice* pPhysicalDevices) {
    args_vkEnumeratePhysicalDevices args = {instance, pPhysicalDeviceCount, pPhysicalDevices};
    return (VkResult)ask(C_vkEnumeratePhysicalDevices, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceFeatures(VkPhysicalDevice physicalDevice, VkPhysicalDeviceFeatures* pFeatures) {
    args_vkGetPhysicalDeviceFeatures args = {physicalDevice, pFeatures};
    ask(C_vkGetPhysicalDeviceFeatures, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceFormatProperties(VkPhysicalDevice physicalDevice, VkFormat format, VkFormatProperties* pFormatProperties) {
    args_vkGetPhysicalDeviceFormatProperties args = {physicalDevice, format, pFormatProperties};
    ask(C_vkGetPhysicalDeviceFormatProperties, &args, 1);
}
STUB VkResult auto_vkGetPhysicalDeviceImageFormatProperties(VkPhysicalDevice physicalDevice, VkFormat format, VkImageType type, VkImageTiling tiling, VkImageUsageFlags usage, VkImageCreateFlags flags, VkImageFormatProperties* pImageFormatProperties) {
    args_vkGetPhysicalDeviceImageFormatProperties args = {physicalDevice, format, type, tiling, usage, flags, pImageFormatProperties};
    return (VkResult)ask(C_vkGetPhysicalDeviceImageFormatProperties, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceProperties(VkPhysicalDevice physicalDevice, VkPhysicalDeviceProperties* pProperties) {
    args_vkGetPhysicalDeviceProperties args = {physicalDevice, pProperties};
    ask(C_vkGetPhysicalDeviceProperties, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceQueueFamilyProperties(VkPhysicalDevice physicalDevice, uint32_t* pQueueFamilyPropertyCount, VkQueueFamilyProperties* pQueueFamilyProperties) {
    args_vkGetPhysicalDeviceQueueFamilyProperties args = {physicalDevice, pQueueFamilyPropertyCount, pQueueFamilyProperties};
    ask(C_vkGetPhysicalDeviceQueueFamilyProperties, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceMemoryProperties(VkPhysicalDevice physicalDevice, VkPhysicalDeviceMemoryProperties* pMemoryProperties) {
    args_vkGetPhysicalDeviceMemoryProperties args = {physicalDevice, pMemoryProperties};
    ask(C_vkGetPhysicalDeviceMemoryProperties, &args, 1);
}
STUB PFN_vkVoidFunction auto_vkGetInstanceProcAddr(VkInstance instance, const char* pName) {
    args_vkGetInstanceProcAddr args = {instance, pName};
    return (PFN_vkVoidFunction)ask(C_vkGetInstanceProcAddr, &args, 1);
}
STUB PFN_vkVoidFunction auto_vkGetDeviceProcAddr(VkDevice device, const char* pName) {
    args_vkGetDeviceProcAddr args = {device, pName};
    return (PFN_vkVoidFunction)ask(C_vkGetDeviceProcAddr, &args, 1);
}
STUB VkResult auto_vkCreateDevice(VkPhysicalDevice physicalDevice, const VkDeviceCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkDevice* pDevice) {
    args_vkCreateDevice args = {physicalDevice, pCreateInfo, pAllocator, pDevice};
    return (VkResult)ask(C_vkCreateDevice, &args, 1);
}
STUB void auto_vkDestroyDevice(VkDevice device, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyDevice args = {device, pAllocator};
    struct object *old = (struct object *)device;
    ask(C_vkDestroyDevice, &args, 0);
    drop(old);
}
STUB VkResult auto_vkEnumerateInstanceExtensionProperties(const char* pLayerName, uint32_t* pPropertyCount, VkExtensionProperties* pProperties) {
    args_vkEnumerateInstanceExtensionProperties args = {pLayerName, pPropertyCount, pProperties};
    return (VkResult)ask(C_vkEnumerateInstanceExtensionProperties, &args, 1);
}
STUB VkResult auto_vkEnumerateDeviceExtensionProperties(VkPhysicalDevice physicalDevice, const char* pLayerName, uint32_t* pPropertyCount, VkExtensionProperties* pProperties) {
    args_vkEnumerateDeviceExtensionProperties args = {physicalDevice, pLayerName, pPropertyCount, pProperties};
    return (VkResult)ask(C_vkEnumerateDeviceExtensionProperties, &args, 1);
}
STUB VkResult auto_vkEnumerateInstanceLayerProperties(uint32_t* pPropertyCount, VkLayerProperties* pProperties) {
    args_vkEnumerateInstanceLayerProperties args = {pPropertyCount, pProperties};
    return (VkResult)ask(C_vkEnumerateInstanceLayerProperties, &args, 1);
}
STUB VkResult auto_vkEnumerateDeviceLayerProperties(VkPhysicalDevice physicalDevice, uint32_t* pPropertyCount, VkLayerProperties* pProperties) {
    args_vkEnumerateDeviceLayerProperties args = {physicalDevice, pPropertyCount, pProperties};
    return (VkResult)ask(C_vkEnumerateDeviceLayerProperties, &args, 1);
}
STUB void auto_vkGetDeviceQueue(VkDevice device, uint32_t queueFamilyIndex, uint32_t queueIndex, VkQueue* pQueue) {
    args_vkGetDeviceQueue args = {device, queueFamilyIndex, queueIndex, pQueue};
    ask(C_vkGetDeviceQueue, &args, 0);
}
STUB VkResult auto_vkQueueSubmit(VkQueue queue, uint32_t submitCount, const VkSubmitInfo* pSubmits, VkFence fence) {
    args_vkQueueSubmit args = {queue, submitCount, pSubmits, fence};
    return (VkResult)ask(C_vkQueueSubmit, &args, 0);
}
STUB VkResult auto_vkQueueWaitIdle(VkQueue queue) {
    args_vkQueueWaitIdle args = {queue};
    return (VkResult)ask(C_vkQueueWaitIdle, &args, 1);
}
STUB VkResult auto_vkDeviceWaitIdle(VkDevice device) {
    args_vkDeviceWaitIdle args = {device};
    return (VkResult)ask(C_vkDeviceWaitIdle, &args, 1);
}
STUB VkResult auto_vkAllocateMemory(VkDevice device, const VkMemoryAllocateInfo* pAllocateInfo, const VkAllocationCallbacks* pAllocator, VkDeviceMemory* pMemory) {
    args_vkAllocateMemory args = {device, pAllocateInfo, pAllocator, pMemory};
    return (VkResult)ask(C_vkAllocateMemory, &args, 1);
}
STUB void auto_vkFreeMemory(VkDevice device, VkDeviceMemory memory, const VkAllocationCallbacks* pAllocator) {
    args_vkFreeMemory args = {device, memory, pAllocator};
    ask(C_vkFreeMemory, &args, 0);
}
STUB VkResult auto_vkMapMemory(VkDevice device, VkDeviceMemory memory, VkDeviceSize offset, VkDeviceSize size, VkMemoryMapFlags flags, void** ppData) {
    args_vkMapMemory args = {device, memory, offset, size, flags, ppData};
    return (VkResult)ask(C_vkMapMemory, &args, 1);
}
STUB void auto_vkUnmapMemory(VkDevice device, VkDeviceMemory memory) {
    args_vkUnmapMemory args = {device, memory};
    ask(C_vkUnmapMemory, &args, 0);
}
STUB VkResult auto_vkFlushMappedMemoryRanges(VkDevice device, uint32_t memoryRangeCount, const VkMappedMemoryRange* pMemoryRanges) {
    args_vkFlushMappedMemoryRanges args = {device, memoryRangeCount, pMemoryRanges};
    return (VkResult)ask(C_vkFlushMappedMemoryRanges, &args, 1);
}
STUB VkResult auto_vkInvalidateMappedMemoryRanges(VkDevice device, uint32_t memoryRangeCount, const VkMappedMemoryRange* pMemoryRanges) {
    args_vkInvalidateMappedMemoryRanges args = {device, memoryRangeCount, pMemoryRanges};
    return (VkResult)ask(C_vkInvalidateMappedMemoryRanges, &args, 1);
}
STUB void auto_vkGetDeviceMemoryCommitment(VkDevice device, VkDeviceMemory memory, VkDeviceSize* pCommittedMemoryInBytes) {
    args_vkGetDeviceMemoryCommitment args = {device, memory, pCommittedMemoryInBytes};
    ask(C_vkGetDeviceMemoryCommitment, &args, 1);
}
STUB VkResult auto_vkBindBufferMemory(VkDevice device, VkBuffer buffer, VkDeviceMemory memory, VkDeviceSize memoryOffset) {
    args_vkBindBufferMemory args = {device, buffer, memory, memoryOffset};
    return (VkResult)ask(C_vkBindBufferMemory, &args, 0);
}
STUB VkResult auto_vkBindImageMemory(VkDevice device, VkImage image, VkDeviceMemory memory, VkDeviceSize memoryOffset) {
    args_vkBindImageMemory args = {device, image, memory, memoryOffset};
    return (VkResult)ask(C_vkBindImageMemory, &args, 0);
}
STUB void auto_vkGetBufferMemoryRequirements(VkDevice device, VkBuffer buffer, VkMemoryRequirements* pMemoryRequirements) {
    args_vkGetBufferMemoryRequirements args = {device, buffer, pMemoryRequirements};
    ask(C_vkGetBufferMemoryRequirements, &args, 1);
}
STUB void auto_vkGetImageMemoryRequirements(VkDevice device, VkImage image, VkMemoryRequirements* pMemoryRequirements) {
    args_vkGetImageMemoryRequirements args = {device, image, pMemoryRequirements};
    ask(C_vkGetImageMemoryRequirements, &args, 1);
}
STUB void auto_vkGetImageSparseMemoryRequirements(VkDevice device, VkImage image, uint32_t* pSparseMemoryRequirementCount, VkSparseImageMemoryRequirements* pSparseMemoryRequirements) {
    args_vkGetImageSparseMemoryRequirements args = {device, image, pSparseMemoryRequirementCount, pSparseMemoryRequirements};
    ask(C_vkGetImageSparseMemoryRequirements, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceSparseImageFormatProperties(VkPhysicalDevice physicalDevice, VkFormat format, VkImageType type, VkSampleCountFlagBits samples, VkImageUsageFlags usage, VkImageTiling tiling, uint32_t* pPropertyCount, VkSparseImageFormatProperties* pProperties) {
    args_vkGetPhysicalDeviceSparseImageFormatProperties args = {physicalDevice, format, type, samples, usage, tiling, pPropertyCount, pProperties};
    ask(C_vkGetPhysicalDeviceSparseImageFormatProperties, &args, 1);
}
STUB VkResult auto_vkQueueBindSparse(VkQueue queue, uint32_t bindInfoCount, const VkBindSparseInfo* pBindInfo, VkFence fence) {
    args_vkQueueBindSparse args = {queue, bindInfoCount, pBindInfo, fence};
    return (VkResult)ask(C_vkQueueBindSparse, &args, 1);
}
STUB VkResult auto_vkCreateFence(VkDevice device, const VkFenceCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkFence* pFence) {
    args_vkCreateFence args = {device, pCreateInfo, pAllocator, pFence};
    return (VkResult)ask(C_vkCreateFence, &args, 0);
}
STUB void auto_vkDestroyFence(VkDevice device, VkFence fence, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyFence args = {device, fence, pAllocator};
    struct object *old = (struct object *)fence;
    ask(C_vkDestroyFence, &args, 0);
    drop(old);
}
STUB VkResult auto_vkResetFences(VkDevice device, uint32_t fenceCount, const VkFence* pFences) {
    args_vkResetFences args = {device, fenceCount, pFences};
    return (VkResult)ask(C_vkResetFences, &args, 0);
}
STUB VkResult auto_vkGetFenceStatus(VkDevice device, VkFence fence) {
    args_vkGetFenceStatus args = {device, fence};
    return (VkResult)ask(C_vkGetFenceStatus, &args, 1);
}
STUB VkResult auto_vkWaitForFences(VkDevice device, uint32_t fenceCount, const VkFence* pFences, VkBool32 waitAll, uint64_t timeout) {
    args_vkWaitForFences args = {device, fenceCount, pFences, waitAll, timeout};
    return (VkResult)ask(C_vkWaitForFences, &args, 1);
}
STUB VkResult auto_vkCreateSemaphore(VkDevice device, const VkSemaphoreCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkSemaphore* pSemaphore) {
    args_vkCreateSemaphore args = {device, pCreateInfo, pAllocator, pSemaphore};
    return (VkResult)ask(C_vkCreateSemaphore, &args, 0);
}
STUB void auto_vkDestroySemaphore(VkDevice device, VkSemaphore semaphore, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroySemaphore args = {device, semaphore, pAllocator};
    struct object *old = (struct object *)semaphore;
    ask(C_vkDestroySemaphore, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateQueryPool(VkDevice device, const VkQueryPoolCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkQueryPool* pQueryPool) {
    args_vkCreateQueryPool args = {device, pCreateInfo, pAllocator, pQueryPool};
    return (VkResult)ask(C_vkCreateQueryPool, &args, 0);
}
STUB void auto_vkDestroyQueryPool(VkDevice device, VkQueryPool queryPool, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyQueryPool args = {device, queryPool, pAllocator};
    struct object *old = (struct object *)queryPool;
    ask(C_vkDestroyQueryPool, &args, 0);
    drop(old);
}
STUB VkResult auto_vkGetQueryPoolResults(VkDevice device, VkQueryPool queryPool, uint32_t firstQuery, uint32_t queryCount, size_t dataSize, void* pData, VkDeviceSize stride, VkQueryResultFlags flags) {
    args_vkGetQueryPoolResults args = {device, queryPool, firstQuery, queryCount, dataSize, pData, stride, flags};
    return (VkResult)ask(C_vkGetQueryPoolResults, &args, 1);
}
STUB VkResult auto_vkCreateBuffer(VkDevice device, const VkBufferCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkBuffer* pBuffer) {
    args_vkCreateBuffer args = {device, pCreateInfo, pAllocator, pBuffer};
    return (VkResult)ask(C_vkCreateBuffer, &args, 0);
}
STUB void auto_vkDestroyBuffer(VkDevice device, VkBuffer buffer, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyBuffer args = {device, buffer, pAllocator};
    struct object *old = (struct object *)buffer;
    ask(C_vkDestroyBuffer, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateImage(VkDevice device, const VkImageCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkImage* pImage) {
    args_vkCreateImage args = {device, pCreateInfo, pAllocator, pImage};
    return (VkResult)ask(C_vkCreateImage, &args, 1);
}
STUB void auto_vkDestroyImage(VkDevice device, VkImage image, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyImage args = {device, image, pAllocator};
    struct object *old = (struct object *)image;
    ask(C_vkDestroyImage, &args, 0);
    drop(old);
}
STUB void auto_vkGetImageSubresourceLayout(VkDevice device, VkImage image, const VkImageSubresource* pSubresource, VkSubresourceLayout* pLayout) {
    args_vkGetImageSubresourceLayout args = {device, image, pSubresource, pLayout};
    ask(C_vkGetImageSubresourceLayout, &args, 1);
}
STUB VkResult auto_vkCreateImageView(VkDevice device, const VkImageViewCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkImageView* pView) {
    args_vkCreateImageView args = {device, pCreateInfo, pAllocator, pView};
    return (VkResult)ask(C_vkCreateImageView, &args, 0);
}
STUB void auto_vkDestroyImageView(VkDevice device, VkImageView imageView, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyImageView args = {device, imageView, pAllocator};
    struct object *old = (struct object *)imageView;
    ask(C_vkDestroyImageView, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateCommandPool(VkDevice device, const VkCommandPoolCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkCommandPool* pCommandPool) {
    args_vkCreateCommandPool args = {device, pCreateInfo, pAllocator, pCommandPool};
    return (VkResult)ask(C_vkCreateCommandPool, &args, 0);
}
STUB void auto_vkDestroyCommandPool(VkDevice device, VkCommandPool commandPool, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyCommandPool args = {device, commandPool, pAllocator};
    struct object *old = (struct object *)commandPool;
    ask(C_vkDestroyCommandPool, &args, 0);
    drop(old);
}
STUB VkResult auto_vkResetCommandPool(VkDevice device, VkCommandPool commandPool, VkCommandPoolResetFlags flags) {
    args_vkResetCommandPool args = {device, commandPool, flags};
    return (VkResult)ask(C_vkResetCommandPool, &args, 0);
}
STUB VkResult auto_vkAllocateCommandBuffers(VkDevice device, const VkCommandBufferAllocateInfo* pAllocateInfo, VkCommandBuffer* pCommandBuffers) {
    args_vkAllocateCommandBuffers args = {device, pAllocateInfo, pCommandBuffers};
    return (VkResult)ask(C_vkAllocateCommandBuffers, &args, 0);
}
STUB void auto_vkFreeCommandBuffers(VkDevice device, VkCommandPool commandPool, uint32_t commandBufferCount, const VkCommandBuffer* pCommandBuffers) {
    args_vkFreeCommandBuffers args = {device, commandPool, commandBufferCount, pCommandBuffers};
    ask(C_vkFreeCommandBuffers, &args, 0);
}
STUB VkResult auto_vkBeginCommandBuffer(VkCommandBuffer commandBuffer, const VkCommandBufferBeginInfo* pBeginInfo) {
    args_vkBeginCommandBuffer args = {commandBuffer, pBeginInfo};
    return (VkResult)ask(C_vkBeginCommandBuffer, &args, 0);
}
STUB VkResult auto_vkEndCommandBuffer(VkCommandBuffer commandBuffer) {
    args_vkEndCommandBuffer args = {commandBuffer};
    return (VkResult)ask(C_vkEndCommandBuffer, &args, 0);
}
STUB VkResult auto_vkResetCommandBuffer(VkCommandBuffer commandBuffer, VkCommandBufferResetFlags flags) {
    args_vkResetCommandBuffer args = {commandBuffer, flags};
    return (VkResult)ask(C_vkResetCommandBuffer, &args, 0);
}
STUB void auto_vkCmdCopyBuffer(VkCommandBuffer commandBuffer, VkBuffer srcBuffer, VkBuffer dstBuffer, uint32_t regionCount, const VkBufferCopy* pRegions) {
    args_vkCmdCopyBuffer args = {commandBuffer, srcBuffer, dstBuffer, regionCount, pRegions};
    ask(C_vkCmdCopyBuffer, &args, 0);
}
STUB void auto_vkCmdCopyImage(VkCommandBuffer commandBuffer, VkImage srcImage, VkImageLayout srcImageLayout, VkImage dstImage, VkImageLayout dstImageLayout, uint32_t regionCount, const VkImageCopy* pRegions) {
    args_vkCmdCopyImage args = {commandBuffer, srcImage, srcImageLayout, dstImage, dstImageLayout, regionCount, pRegions};
    ask(C_vkCmdCopyImage, &args, 0);
}
STUB void auto_vkCmdCopyBufferToImage(VkCommandBuffer commandBuffer, VkBuffer srcBuffer, VkImage dstImage, VkImageLayout dstImageLayout, uint32_t regionCount, const VkBufferImageCopy* pRegions) {
    args_vkCmdCopyBufferToImage args = {commandBuffer, srcBuffer, dstImage, dstImageLayout, regionCount, pRegions};
    ask(C_vkCmdCopyBufferToImage, &args, 0);
}
STUB void auto_vkCmdCopyImageToBuffer(VkCommandBuffer commandBuffer, VkImage srcImage, VkImageLayout srcImageLayout, VkBuffer dstBuffer, uint32_t regionCount, const VkBufferImageCopy* pRegions) {
    args_vkCmdCopyImageToBuffer args = {commandBuffer, srcImage, srcImageLayout, dstBuffer, regionCount, pRegions};
    ask(C_vkCmdCopyImageToBuffer, &args, 0);
}
STUB void auto_vkCmdUpdateBuffer(VkCommandBuffer commandBuffer, VkBuffer dstBuffer, VkDeviceSize dstOffset, VkDeviceSize dataSize, const void* pData) {
    args_vkCmdUpdateBuffer args = {commandBuffer, dstBuffer, dstOffset, dataSize, pData};
    ask(C_vkCmdUpdateBuffer, &args, 0);
}
STUB void auto_vkCmdFillBuffer(VkCommandBuffer commandBuffer, VkBuffer dstBuffer, VkDeviceSize dstOffset, VkDeviceSize size, uint32_t data) {
    args_vkCmdFillBuffer args = {commandBuffer, dstBuffer, dstOffset, size, data};
    ask(C_vkCmdFillBuffer, &args, 0);
}
STUB void auto_vkCmdPipelineBarrier(VkCommandBuffer commandBuffer, VkPipelineStageFlags srcStageMask, VkPipelineStageFlags dstStageMask, VkDependencyFlags dependencyFlags, uint32_t memoryBarrierCount, const VkMemoryBarrier* pMemoryBarriers, uint32_t bufferMemoryBarrierCount, const VkBufferMemoryBarrier* pBufferMemoryBarriers, uint32_t imageMemoryBarrierCount, const VkImageMemoryBarrier* pImageMemoryBarriers) {
    args_vkCmdPipelineBarrier args = {commandBuffer, srcStageMask, dstStageMask, dependencyFlags, memoryBarrierCount, pMemoryBarriers, bufferMemoryBarrierCount, pBufferMemoryBarriers, imageMemoryBarrierCount, pImageMemoryBarriers};
    ask(C_vkCmdPipelineBarrier, &args, 0);
}
STUB void auto_vkCmdBeginQuery(VkCommandBuffer commandBuffer, VkQueryPool queryPool, uint32_t query, VkQueryControlFlags flags) {
    args_vkCmdBeginQuery args = {commandBuffer, queryPool, query, flags};
    ask(C_vkCmdBeginQuery, &args, 0);
}
STUB void auto_vkCmdEndQuery(VkCommandBuffer commandBuffer, VkQueryPool queryPool, uint32_t query) {
    args_vkCmdEndQuery args = {commandBuffer, queryPool, query};
    ask(C_vkCmdEndQuery, &args, 0);
}
STUB void auto_vkCmdResetQueryPool(VkCommandBuffer commandBuffer, VkQueryPool queryPool, uint32_t firstQuery, uint32_t queryCount) {
    args_vkCmdResetQueryPool args = {commandBuffer, queryPool, firstQuery, queryCount};
    ask(C_vkCmdResetQueryPool, &args, 0);
}
STUB void auto_vkCmdWriteTimestamp(VkCommandBuffer commandBuffer, VkPipelineStageFlagBits pipelineStage, VkQueryPool queryPool, uint32_t query) {
    args_vkCmdWriteTimestamp args = {commandBuffer, pipelineStage, queryPool, query};
    ask(C_vkCmdWriteTimestamp, &args, 0);
}
STUB void auto_vkCmdCopyQueryPoolResults(VkCommandBuffer commandBuffer, VkQueryPool queryPool, uint32_t firstQuery, uint32_t queryCount, VkBuffer dstBuffer, VkDeviceSize dstOffset, VkDeviceSize stride, VkQueryResultFlags flags) {
    args_vkCmdCopyQueryPoolResults args = {commandBuffer, queryPool, firstQuery, queryCount, dstBuffer, dstOffset, stride, flags};
    ask(C_vkCmdCopyQueryPoolResults, &args, 0);
}
STUB void auto_vkCmdExecuteCommands(VkCommandBuffer commandBuffer, uint32_t commandBufferCount, const VkCommandBuffer* pCommandBuffers) {
    args_vkCmdExecuteCommands args = {commandBuffer, commandBufferCount, pCommandBuffers};
    ask(C_vkCmdExecuteCommands, &args, 0);
}
STUB VkResult auto_vkCreateEvent(VkDevice device, const VkEventCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkEvent* pEvent) {
    args_vkCreateEvent args = {device, pCreateInfo, pAllocator, pEvent};
    return (VkResult)ask(C_vkCreateEvent, &args, 0);
}
STUB void auto_vkDestroyEvent(VkDevice device, VkEvent event, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyEvent args = {device, event, pAllocator};
    struct object *old = (struct object *)event;
    ask(C_vkDestroyEvent, &args, 0);
    drop(old);
}
STUB VkResult auto_vkGetEventStatus(VkDevice device, VkEvent event) {
    args_vkGetEventStatus args = {device, event};
    return (VkResult)ask(C_vkGetEventStatus, &args, 1);
}
STUB VkResult auto_vkSetEvent(VkDevice device, VkEvent event) {
    args_vkSetEvent args = {device, event};
    return (VkResult)ask(C_vkSetEvent, &args, 0);
}
STUB VkResult auto_vkResetEvent(VkDevice device, VkEvent event) {
    args_vkResetEvent args = {device, event};
    return (VkResult)ask(C_vkResetEvent, &args, 0);
}
STUB VkResult auto_vkCreateBufferView(VkDevice device, const VkBufferViewCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkBufferView* pView) {
    args_vkCreateBufferView args = {device, pCreateInfo, pAllocator, pView};
    return (VkResult)ask(C_vkCreateBufferView, &args, 0);
}
STUB void auto_vkDestroyBufferView(VkDevice device, VkBufferView bufferView, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyBufferView args = {device, bufferView, pAllocator};
    struct object *old = (struct object *)bufferView;
    ask(C_vkDestroyBufferView, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateShaderModule(VkDevice device, const VkShaderModuleCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkShaderModule* pShaderModule) {
    args_vkCreateShaderModule args = {device, pCreateInfo, pAllocator, pShaderModule};
    return (VkResult)ask(C_vkCreateShaderModule, &args, 0);
}
STUB void auto_vkDestroyShaderModule(VkDevice device, VkShaderModule shaderModule, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyShaderModule args = {device, shaderModule, pAllocator};
    struct object *old = (struct object *)shaderModule;
    ask(C_vkDestroyShaderModule, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreatePipelineCache(VkDevice device, const VkPipelineCacheCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkPipelineCache* pPipelineCache) {
    args_vkCreatePipelineCache args = {device, pCreateInfo, pAllocator, pPipelineCache};
    return (VkResult)ask(C_vkCreatePipelineCache, &args, 1);
}
STUB void auto_vkDestroyPipelineCache(VkDevice device, VkPipelineCache pipelineCache, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyPipelineCache args = {device, pipelineCache, pAllocator};
    struct object *old = (struct object *)pipelineCache;
    ask(C_vkDestroyPipelineCache, &args, 0);
    drop(old);
}
STUB VkResult auto_vkGetPipelineCacheData(VkDevice device, VkPipelineCache pipelineCache, size_t* pDataSize, void* pData) {
    args_vkGetPipelineCacheData args = {device, pipelineCache, pDataSize, pData};
    return (VkResult)ask(C_vkGetPipelineCacheData, &args, 1);
}
STUB VkResult auto_vkMergePipelineCaches(VkDevice device, VkPipelineCache dstCache, uint32_t srcCacheCount, const VkPipelineCache* pSrcCaches) {
    args_vkMergePipelineCaches args = {device, dstCache, srcCacheCount, pSrcCaches};
    return (VkResult)ask(C_vkMergePipelineCaches, &args, 1);
}
STUB VkResult auto_vkCreateComputePipelines(VkDevice device, VkPipelineCache pipelineCache, uint32_t createInfoCount, const VkComputePipelineCreateInfo* pCreateInfos, const VkAllocationCallbacks* pAllocator, VkPipeline* pPipelines) {
    args_vkCreateComputePipelines args = {device, pipelineCache, createInfoCount, pCreateInfos, pAllocator, pPipelines};
    return (VkResult)ask(C_vkCreateComputePipelines, &args, 1);
}
STUB void auto_vkDestroyPipeline(VkDevice device, VkPipeline pipeline, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyPipeline args = {device, pipeline, pAllocator};
    struct object *old = (struct object *)pipeline;
    ask(C_vkDestroyPipeline, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreatePipelineLayout(VkDevice device, const VkPipelineLayoutCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkPipelineLayout* pPipelineLayout) {
    args_vkCreatePipelineLayout args = {device, pCreateInfo, pAllocator, pPipelineLayout};
    return (VkResult)ask(C_vkCreatePipelineLayout, &args, 0);
}
STUB void auto_vkDestroyPipelineLayout(VkDevice device, VkPipelineLayout pipelineLayout, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyPipelineLayout args = {device, pipelineLayout, pAllocator};
    struct object *old = (struct object *)pipelineLayout;
    ask(C_vkDestroyPipelineLayout, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateSampler(VkDevice device, const VkSamplerCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkSampler* pSampler) {
    args_vkCreateSampler args = {device, pCreateInfo, pAllocator, pSampler};
    return (VkResult)ask(C_vkCreateSampler, &args, 0);
}
STUB void auto_vkDestroySampler(VkDevice device, VkSampler sampler, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroySampler args = {device, sampler, pAllocator};
    struct object *old = (struct object *)sampler;
    ask(C_vkDestroySampler, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateDescriptorSetLayout(VkDevice device, const VkDescriptorSetLayoutCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkDescriptorSetLayout* pSetLayout) {
    args_vkCreateDescriptorSetLayout args = {device, pCreateInfo, pAllocator, pSetLayout};
    return (VkResult)ask(C_vkCreateDescriptorSetLayout, &args, 0);
}
STUB void auto_vkDestroyDescriptorSetLayout(VkDevice device, VkDescriptorSetLayout descriptorSetLayout, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyDescriptorSetLayout args = {device, descriptorSetLayout, pAllocator};
    struct object *old = (struct object *)descriptorSetLayout;
    ask(C_vkDestroyDescriptorSetLayout, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateDescriptorPool(VkDevice device, const VkDescriptorPoolCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkDescriptorPool* pDescriptorPool) {
    args_vkCreateDescriptorPool args = {device, pCreateInfo, pAllocator, pDescriptorPool};
    return (VkResult)ask(C_vkCreateDescriptorPool, &args, 0);
}
STUB void auto_vkDestroyDescriptorPool(VkDevice device, VkDescriptorPool descriptorPool, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyDescriptorPool args = {device, descriptorPool, pAllocator};
    struct object *old = (struct object *)descriptorPool;
    ask(C_vkDestroyDescriptorPool, &args, 0);
    drop(old);
}
STUB VkResult auto_vkResetDescriptorPool(VkDevice device, VkDescriptorPool descriptorPool, VkDescriptorPoolResetFlags flags) {
    args_vkResetDescriptorPool args = {device, descriptorPool, flags};
    return (VkResult)ask(C_vkResetDescriptorPool, &args, 0);
}
STUB VkResult auto_vkAllocateDescriptorSets(VkDevice device, const VkDescriptorSetAllocateInfo* pAllocateInfo, VkDescriptorSet* pDescriptorSets) {
    args_vkAllocateDescriptorSets args = {device, pAllocateInfo, pDescriptorSets};
    return (VkResult)ask(C_vkAllocateDescriptorSets, &args, 1);
}
STUB VkResult auto_vkFreeDescriptorSets(VkDevice device, VkDescriptorPool descriptorPool, uint32_t descriptorSetCount, const VkDescriptorSet* pDescriptorSets) {
    args_vkFreeDescriptorSets args = {device, descriptorPool, descriptorSetCount, pDescriptorSets};
    return (VkResult)ask(C_vkFreeDescriptorSets, &args, 0);
}
STUB void auto_vkUpdateDescriptorSets(VkDevice device, uint32_t descriptorWriteCount, const VkWriteDescriptorSet* pDescriptorWrites, uint32_t descriptorCopyCount, const VkCopyDescriptorSet* pDescriptorCopies) {
    args_vkUpdateDescriptorSets args = {device, descriptorWriteCount, pDescriptorWrites, descriptorCopyCount, pDescriptorCopies};
    ask(C_vkUpdateDescriptorSets, &args, 0);
}
STUB void auto_vkCmdBindPipeline(VkCommandBuffer commandBuffer, VkPipelineBindPoint pipelineBindPoint, VkPipeline pipeline) {
    args_vkCmdBindPipeline args = {commandBuffer, pipelineBindPoint, pipeline};
    ask(C_vkCmdBindPipeline, &args, 0);
}
STUB void auto_vkCmdBindDescriptorSets(VkCommandBuffer commandBuffer, VkPipelineBindPoint pipelineBindPoint, VkPipelineLayout layout, uint32_t firstSet, uint32_t descriptorSetCount, const VkDescriptorSet* pDescriptorSets, uint32_t dynamicOffsetCount, const uint32_t* pDynamicOffsets) {
    args_vkCmdBindDescriptorSets args = {commandBuffer, pipelineBindPoint, layout, firstSet, descriptorSetCount, pDescriptorSets, dynamicOffsetCount, pDynamicOffsets};
    ask(C_vkCmdBindDescriptorSets, &args, 0);
}
STUB void auto_vkCmdClearColorImage(VkCommandBuffer commandBuffer, VkImage image, VkImageLayout imageLayout, const VkClearColorValue* pColor, uint32_t rangeCount, const VkImageSubresourceRange* pRanges) {
    args_vkCmdClearColorImage args = {commandBuffer, image, imageLayout, pColor, rangeCount, pRanges};
    ask(C_vkCmdClearColorImage, &args, 0);
}
STUB void auto_vkCmdDispatch(VkCommandBuffer commandBuffer, uint32_t groupCountX, uint32_t groupCountY, uint32_t groupCountZ) {
    args_vkCmdDispatch args = {commandBuffer, groupCountX, groupCountY, groupCountZ};
    ask(C_vkCmdDispatch, &args, 0);
}
STUB void auto_vkCmdDispatchIndirect(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset) {
    args_vkCmdDispatchIndirect args = {commandBuffer, buffer, offset};
    ask(C_vkCmdDispatchIndirect, &args, 0);
}
STUB void auto_vkCmdSetEvent(VkCommandBuffer commandBuffer, VkEvent event, VkPipelineStageFlags stageMask) {
    args_vkCmdSetEvent args = {commandBuffer, event, stageMask};
    ask(C_vkCmdSetEvent, &args, 0);
}
STUB void auto_vkCmdResetEvent(VkCommandBuffer commandBuffer, VkEvent event, VkPipelineStageFlags stageMask) {
    args_vkCmdResetEvent args = {commandBuffer, event, stageMask};
    ask(C_vkCmdResetEvent, &args, 0);
}
STUB void auto_vkCmdWaitEvents(VkCommandBuffer commandBuffer, uint32_t eventCount, const VkEvent* pEvents, VkPipelineStageFlags srcStageMask, VkPipelineStageFlags dstStageMask, uint32_t memoryBarrierCount, const VkMemoryBarrier* pMemoryBarriers, uint32_t bufferMemoryBarrierCount, const VkBufferMemoryBarrier* pBufferMemoryBarriers, uint32_t imageMemoryBarrierCount, const VkImageMemoryBarrier* pImageMemoryBarriers) {
    args_vkCmdWaitEvents args = {commandBuffer, eventCount, pEvents, srcStageMask, dstStageMask, memoryBarrierCount, pMemoryBarriers, bufferMemoryBarrierCount, pBufferMemoryBarriers, imageMemoryBarrierCount, pImageMemoryBarriers};
    ask(C_vkCmdWaitEvents, &args, 0);
}
STUB void auto_vkCmdPushConstants(VkCommandBuffer commandBuffer, VkPipelineLayout layout, VkShaderStageFlags stageFlags, uint32_t offset, uint32_t size, const void* pValues) {
    args_vkCmdPushConstants args = {commandBuffer, layout, stageFlags, offset, size, pValues};
    ask(C_vkCmdPushConstants, &args, 0);
}
STUB VkResult auto_vkCreateGraphicsPipelines(VkDevice device, VkPipelineCache pipelineCache, uint32_t createInfoCount, const VkGraphicsPipelineCreateInfo* pCreateInfos, const VkAllocationCallbacks* pAllocator, VkPipeline* pPipelines) {
    args_vkCreateGraphicsPipelines args = {device, pipelineCache, createInfoCount, pCreateInfos, pAllocator, pPipelines};
    return (VkResult)ask(C_vkCreateGraphicsPipelines, &args, 1);
}
STUB VkResult auto_vkCreateFramebuffer(VkDevice device, const VkFramebufferCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkFramebuffer* pFramebuffer) {
    args_vkCreateFramebuffer args = {device, pCreateInfo, pAllocator, pFramebuffer};
    return (VkResult)ask(C_vkCreateFramebuffer, &args, 0);
}
STUB void auto_vkDestroyFramebuffer(VkDevice device, VkFramebuffer framebuffer, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyFramebuffer args = {device, framebuffer, pAllocator};
    struct object *old = (struct object *)framebuffer;
    ask(C_vkDestroyFramebuffer, &args, 0);
    drop(old);
}
STUB VkResult auto_vkCreateRenderPass(VkDevice device, const VkRenderPassCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkRenderPass* pRenderPass) {
    args_vkCreateRenderPass args = {device, pCreateInfo, pAllocator, pRenderPass};
    return (VkResult)ask(C_vkCreateRenderPass, &args, 0);
}
STUB void auto_vkDestroyRenderPass(VkDevice device, VkRenderPass renderPass, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyRenderPass args = {device, renderPass, pAllocator};
    struct object *old = (struct object *)renderPass;
    ask(C_vkDestroyRenderPass, &args, 0);
    drop(old);
}
STUB void auto_vkGetRenderAreaGranularity(VkDevice device, VkRenderPass renderPass, VkExtent2D* pGranularity) {
    args_vkGetRenderAreaGranularity args = {device, renderPass, pGranularity};
    ask(C_vkGetRenderAreaGranularity, &args, 1);
}
STUB void auto_vkCmdSetViewport(VkCommandBuffer commandBuffer, uint32_t firstViewport, uint32_t viewportCount, const VkViewport* pViewports) {
    args_vkCmdSetViewport args = {commandBuffer, firstViewport, viewportCount, pViewports};
    ask(C_vkCmdSetViewport, &args, 0);
}
STUB void auto_vkCmdSetScissor(VkCommandBuffer commandBuffer, uint32_t firstScissor, uint32_t scissorCount, const VkRect2D* pScissors) {
    args_vkCmdSetScissor args = {commandBuffer, firstScissor, scissorCount, pScissors};
    ask(C_vkCmdSetScissor, &args, 0);
}
STUB void auto_vkCmdSetLineWidth(VkCommandBuffer commandBuffer, float lineWidth) {
    args_vkCmdSetLineWidth args = {commandBuffer, lineWidth};
    ask(C_vkCmdSetLineWidth, &args, 0);
}
STUB void auto_vkCmdSetDepthBias(VkCommandBuffer commandBuffer, float depthBiasConstantFactor, float depthBiasClamp, float depthBiasSlopeFactor) {
    args_vkCmdSetDepthBias args = {commandBuffer, depthBiasConstantFactor, depthBiasClamp, depthBiasSlopeFactor};
    ask(C_vkCmdSetDepthBias, &args, 0);
}
STUB void auto_vkCmdSetBlendConstants(VkCommandBuffer commandBuffer, const float blendConstants[4]) {
    args_vkCmdSetBlendConstants args = {commandBuffer, blendConstants};
    ask(C_vkCmdSetBlendConstants, &args, 0);
}
STUB void auto_vkCmdSetDepthBounds(VkCommandBuffer commandBuffer, float minDepthBounds, float maxDepthBounds) {
    args_vkCmdSetDepthBounds args = {commandBuffer, minDepthBounds, maxDepthBounds};
    ask(C_vkCmdSetDepthBounds, &args, 0);
}
STUB void auto_vkCmdSetStencilCompareMask(VkCommandBuffer commandBuffer, VkStencilFaceFlags faceMask, uint32_t compareMask) {
    args_vkCmdSetStencilCompareMask args = {commandBuffer, faceMask, compareMask};
    ask(C_vkCmdSetStencilCompareMask, &args, 0);
}
STUB void auto_vkCmdSetStencilWriteMask(VkCommandBuffer commandBuffer, VkStencilFaceFlags faceMask, uint32_t writeMask) {
    args_vkCmdSetStencilWriteMask args = {commandBuffer, faceMask, writeMask};
    ask(C_vkCmdSetStencilWriteMask, &args, 0);
}
STUB void auto_vkCmdSetStencilReference(VkCommandBuffer commandBuffer, VkStencilFaceFlags faceMask, uint32_t reference) {
    args_vkCmdSetStencilReference args = {commandBuffer, faceMask, reference};
    ask(C_vkCmdSetStencilReference, &args, 0);
}
STUB void auto_vkCmdBindIndexBuffer(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset, VkIndexType indexType) {
    args_vkCmdBindIndexBuffer args = {commandBuffer, buffer, offset, indexType};
    ask(C_vkCmdBindIndexBuffer, &args, 0);
}
STUB void auto_vkCmdBindVertexBuffers(VkCommandBuffer commandBuffer, uint32_t firstBinding, uint32_t bindingCount, const VkBuffer* pBuffers, const VkDeviceSize* pOffsets) {
    args_vkCmdBindVertexBuffers args = {commandBuffer, firstBinding, bindingCount, pBuffers, pOffsets};
    ask(C_vkCmdBindVertexBuffers, &args, 0);
}
STUB void auto_vkCmdDraw(VkCommandBuffer commandBuffer, uint32_t vertexCount, uint32_t instanceCount, uint32_t firstVertex, uint32_t firstInstance) {
    args_vkCmdDraw args = {commandBuffer, vertexCount, instanceCount, firstVertex, firstInstance};
    ask(C_vkCmdDraw, &args, 0);
}
STUB void auto_vkCmdDrawIndexed(VkCommandBuffer commandBuffer, uint32_t indexCount, uint32_t instanceCount, uint32_t firstIndex, int32_t vertexOffset, uint32_t firstInstance) {
    args_vkCmdDrawIndexed args = {commandBuffer, indexCount, instanceCount, firstIndex, vertexOffset, firstInstance};
    ask(C_vkCmdDrawIndexed, &args, 0);
}
STUB void auto_vkCmdDrawIndirect(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset, uint32_t drawCount, uint32_t stride) {
    args_vkCmdDrawIndirect args = {commandBuffer, buffer, offset, drawCount, stride};
    ask(C_vkCmdDrawIndirect, &args, 0);
}
STUB void auto_vkCmdDrawIndexedIndirect(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset, uint32_t drawCount, uint32_t stride) {
    args_vkCmdDrawIndexedIndirect args = {commandBuffer, buffer, offset, drawCount, stride};
    ask(C_vkCmdDrawIndexedIndirect, &args, 0);
}
STUB void auto_vkCmdBlitImage(VkCommandBuffer commandBuffer, VkImage srcImage, VkImageLayout srcImageLayout, VkImage dstImage, VkImageLayout dstImageLayout, uint32_t regionCount, const VkImageBlit* pRegions, VkFilter filter) {
    args_vkCmdBlitImage args = {commandBuffer, srcImage, srcImageLayout, dstImage, dstImageLayout, regionCount, pRegions, filter};
    ask(C_vkCmdBlitImage, &args, 0);
}
STUB void auto_vkCmdClearDepthStencilImage(VkCommandBuffer commandBuffer, VkImage image, VkImageLayout imageLayout, const VkClearDepthStencilValue* pDepthStencil, uint32_t rangeCount, const VkImageSubresourceRange* pRanges) {
    args_vkCmdClearDepthStencilImage args = {commandBuffer, image, imageLayout, pDepthStencil, rangeCount, pRanges};
    ask(C_vkCmdClearDepthStencilImage, &args, 0);
}
STUB void auto_vkCmdClearAttachments(VkCommandBuffer commandBuffer, uint32_t attachmentCount, const VkClearAttachment* pAttachments, uint32_t rectCount, const VkClearRect* pRects) {
    args_vkCmdClearAttachments args = {commandBuffer, attachmentCount, pAttachments, rectCount, pRects};
    ask(C_vkCmdClearAttachments, &args, 0);
}
STUB void auto_vkCmdResolveImage(VkCommandBuffer commandBuffer, VkImage srcImage, VkImageLayout srcImageLayout, VkImage dstImage, VkImageLayout dstImageLayout, uint32_t regionCount, const VkImageResolve* pRegions) {
    args_vkCmdResolveImage args = {commandBuffer, srcImage, srcImageLayout, dstImage, dstImageLayout, regionCount, pRegions};
    ask(C_vkCmdResolveImage, &args, 0);
}
STUB void auto_vkCmdBeginRenderPass(VkCommandBuffer commandBuffer, const VkRenderPassBeginInfo* pRenderPassBegin, VkSubpassContents contents) {
    args_vkCmdBeginRenderPass args = {commandBuffer, pRenderPassBegin, contents};
    ask(C_vkCmdBeginRenderPass, &args, 0);
}
STUB void auto_vkCmdNextSubpass(VkCommandBuffer commandBuffer, VkSubpassContents contents) {
    args_vkCmdNextSubpass args = {commandBuffer, contents};
    ask(C_vkCmdNextSubpass, &args, 0);
}
STUB void auto_vkCmdEndRenderPass(VkCommandBuffer commandBuffer) {
    args_vkCmdEndRenderPass args = {commandBuffer};
    ask(C_vkCmdEndRenderPass, &args, 0);
}
STUB VkResult auto_vkEnumerateInstanceVersion(uint32_t* pApiVersion) {
    args_vkEnumerateInstanceVersion args = {pApiVersion};
    return (VkResult)ask(C_vkEnumerateInstanceVersion, &args, 1);
}
STUB VkResult auto_vkBindBufferMemory2(VkDevice device, uint32_t bindInfoCount, const VkBindBufferMemoryInfo* pBindInfos) {
    args_vkBindBufferMemory2 args = {device, bindInfoCount, pBindInfos};
    return (VkResult)ask(C_vkBindBufferMemory2, &args, 0);
}
STUB VkResult auto_vkBindImageMemory2(VkDevice device, uint32_t bindInfoCount, const VkBindImageMemoryInfo* pBindInfos) {
    args_vkBindImageMemory2 args = {device, bindInfoCount, pBindInfos};
    return (VkResult)ask(C_vkBindImageMemory2, &args, 0);
}
STUB void auto_vkGetDeviceGroupPeerMemoryFeatures(VkDevice device, uint32_t heapIndex, uint32_t localDeviceIndex, uint32_t remoteDeviceIndex, VkPeerMemoryFeatureFlags* pPeerMemoryFeatures) {
    args_vkGetDeviceGroupPeerMemoryFeatures args = {device, heapIndex, localDeviceIndex, remoteDeviceIndex, pPeerMemoryFeatures};
    ask(C_vkGetDeviceGroupPeerMemoryFeatures, &args, 1);
}
STUB void auto_vkCmdSetDeviceMask(VkCommandBuffer commandBuffer, uint32_t deviceMask) {
    args_vkCmdSetDeviceMask args = {commandBuffer, deviceMask};
    ask(C_vkCmdSetDeviceMask, &args, 0);
}
STUB VkResult auto_vkEnumeratePhysicalDeviceGroups(VkInstance instance, uint32_t* pPhysicalDeviceGroupCount, VkPhysicalDeviceGroupProperties* pPhysicalDeviceGroupProperties) {
    args_vkEnumeratePhysicalDeviceGroups args = {instance, pPhysicalDeviceGroupCount, pPhysicalDeviceGroupProperties};
    return (VkResult)ask(C_vkEnumeratePhysicalDeviceGroups, &args, 1);
}
STUB void auto_vkGetImageMemoryRequirements2(VkDevice device, const VkImageMemoryRequirementsInfo2* pInfo, VkMemoryRequirements2* pMemoryRequirements) {
    args_vkGetImageMemoryRequirements2 args = {device, pInfo, pMemoryRequirements};
    ask(C_vkGetImageMemoryRequirements2, &args, 1);
}
STUB void auto_vkGetBufferMemoryRequirements2(VkDevice device, const VkBufferMemoryRequirementsInfo2* pInfo, VkMemoryRequirements2* pMemoryRequirements) {
    args_vkGetBufferMemoryRequirements2 args = {device, pInfo, pMemoryRequirements};
    ask(C_vkGetBufferMemoryRequirements2, &args, 1);
}
STUB void auto_vkGetImageSparseMemoryRequirements2(VkDevice device, const VkImageSparseMemoryRequirementsInfo2* pInfo, uint32_t* pSparseMemoryRequirementCount, VkSparseImageMemoryRequirements2* pSparseMemoryRequirements) {
    args_vkGetImageSparseMemoryRequirements2 args = {device, pInfo, pSparseMemoryRequirementCount, pSparseMemoryRequirements};
    ask(C_vkGetImageSparseMemoryRequirements2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceFeatures2(VkPhysicalDevice physicalDevice, VkPhysicalDeviceFeatures2* pFeatures) {
    args_vkGetPhysicalDeviceFeatures2 args = {physicalDevice, pFeatures};
    ask(C_vkGetPhysicalDeviceFeatures2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceProperties2(VkPhysicalDevice physicalDevice, VkPhysicalDeviceProperties2* pProperties) {
    args_vkGetPhysicalDeviceProperties2 args = {physicalDevice, pProperties};
    ask(C_vkGetPhysicalDeviceProperties2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceFormatProperties2(VkPhysicalDevice physicalDevice, VkFormat format, VkFormatProperties2* pFormatProperties) {
    args_vkGetPhysicalDeviceFormatProperties2 args = {physicalDevice, format, pFormatProperties};
    ask(C_vkGetPhysicalDeviceFormatProperties2, &args, 1);
}
STUB VkResult auto_vkGetPhysicalDeviceImageFormatProperties2(VkPhysicalDevice physicalDevice, const VkPhysicalDeviceImageFormatInfo2* pImageFormatInfo, VkImageFormatProperties2* pImageFormatProperties) {
    args_vkGetPhysicalDeviceImageFormatProperties2 args = {physicalDevice, pImageFormatInfo, pImageFormatProperties};
    return (VkResult)ask(C_vkGetPhysicalDeviceImageFormatProperties2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceQueueFamilyProperties2(VkPhysicalDevice physicalDevice, uint32_t* pQueueFamilyPropertyCount, VkQueueFamilyProperties2* pQueueFamilyProperties) {
    args_vkGetPhysicalDeviceQueueFamilyProperties2 args = {physicalDevice, pQueueFamilyPropertyCount, pQueueFamilyProperties};
    ask(C_vkGetPhysicalDeviceQueueFamilyProperties2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceMemoryProperties2(VkPhysicalDevice physicalDevice, VkPhysicalDeviceMemoryProperties2* pMemoryProperties) {
    args_vkGetPhysicalDeviceMemoryProperties2 args = {physicalDevice, pMemoryProperties};
    ask(C_vkGetPhysicalDeviceMemoryProperties2, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceSparseImageFormatProperties2(VkPhysicalDevice physicalDevice, const VkPhysicalDeviceSparseImageFormatInfo2* pFormatInfo, uint32_t* pPropertyCount, VkSparseImageFormatProperties2* pProperties) {
    args_vkGetPhysicalDeviceSparseImageFormatProperties2 args = {physicalDevice, pFormatInfo, pPropertyCount, pProperties};
    ask(C_vkGetPhysicalDeviceSparseImageFormatProperties2, &args, 1);
}
STUB void auto_vkTrimCommandPool(VkDevice device, VkCommandPool commandPool, VkCommandPoolTrimFlags flags) {
    args_vkTrimCommandPool args = {device, commandPool, flags};
    ask(C_vkTrimCommandPool, &args, 0);
}
STUB void auto_vkGetDeviceQueue2(VkDevice device, const VkDeviceQueueInfo2* pQueueInfo, VkQueue* pQueue) {
    args_vkGetDeviceQueue2 args = {device, pQueueInfo, pQueue};
    ask(C_vkGetDeviceQueue2, &args, 0);
}
STUB void auto_vkGetPhysicalDeviceExternalBufferProperties(VkPhysicalDevice physicalDevice, const VkPhysicalDeviceExternalBufferInfo* pExternalBufferInfo, VkExternalBufferProperties* pExternalBufferProperties) {
    args_vkGetPhysicalDeviceExternalBufferProperties args = {physicalDevice, pExternalBufferInfo, pExternalBufferProperties};
    ask(C_vkGetPhysicalDeviceExternalBufferProperties, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceExternalFenceProperties(VkPhysicalDevice physicalDevice, const VkPhysicalDeviceExternalFenceInfo* pExternalFenceInfo, VkExternalFenceProperties* pExternalFenceProperties) {
    args_vkGetPhysicalDeviceExternalFenceProperties args = {physicalDevice, pExternalFenceInfo, pExternalFenceProperties};
    ask(C_vkGetPhysicalDeviceExternalFenceProperties, &args, 1);
}
STUB void auto_vkGetPhysicalDeviceExternalSemaphoreProperties(VkPhysicalDevice physicalDevice, const VkPhysicalDeviceExternalSemaphoreInfo* pExternalSemaphoreInfo, VkExternalSemaphoreProperties* pExternalSemaphoreProperties) {
    args_vkGetPhysicalDeviceExternalSemaphoreProperties args = {physicalDevice, pExternalSemaphoreInfo, pExternalSemaphoreProperties};
    ask(C_vkGetPhysicalDeviceExternalSemaphoreProperties, &args, 1);
}
STUB void auto_vkCmdDispatchBase(VkCommandBuffer commandBuffer, uint32_t baseGroupX, uint32_t baseGroupY, uint32_t baseGroupZ, uint32_t groupCountX, uint32_t groupCountY, uint32_t groupCountZ) {
    args_vkCmdDispatchBase args = {commandBuffer, baseGroupX, baseGroupY, baseGroupZ, groupCountX, groupCountY, groupCountZ};
    ask(C_vkCmdDispatchBase, &args, 0);
}
STUB VkResult auto_vkCreateDescriptorUpdateTemplate(VkDevice device, const VkDescriptorUpdateTemplateCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkDescriptorUpdateTemplate* pDescriptorUpdateTemplate) {
    args_vkCreateDescriptorUpdateTemplate args = {device, pCreateInfo, pAllocator, pDescriptorUpdateTemplate};
    return (VkResult)ask(C_vkCreateDescriptorUpdateTemplate, &args, 1);
}
STUB void auto_vkDestroyDescriptorUpdateTemplate(VkDevice device, VkDescriptorUpdateTemplate descriptorUpdateTemplate, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyDescriptorUpdateTemplate args = {device, descriptorUpdateTemplate, pAllocator};
    struct object *old = (struct object *)descriptorUpdateTemplate;
    ask(C_vkDestroyDescriptorUpdateTemplate, &args, 0);
    drop(old);
}
STUB void auto_vkUpdateDescriptorSetWithTemplate(VkDevice device, VkDescriptorSet descriptorSet, VkDescriptorUpdateTemplate descriptorUpdateTemplate, const void* pData) {
    args_vkUpdateDescriptorSetWithTemplate args = {device, descriptorSet, descriptorUpdateTemplate, pData};
    ask(C_vkUpdateDescriptorSetWithTemplate, &args, 0);
}
STUB void auto_vkGetDescriptorSetLayoutSupport(VkDevice device, const VkDescriptorSetLayoutCreateInfo* pCreateInfo, VkDescriptorSetLayoutSupport* pSupport) {
    args_vkGetDescriptorSetLayoutSupport args = {device, pCreateInfo, pSupport};
    ask(C_vkGetDescriptorSetLayoutSupport, &args, 1);
}
STUB VkResult auto_vkCreateSamplerYcbcrConversion(VkDevice device, const VkSamplerYcbcrConversionCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkSamplerYcbcrConversion* pYcbcrConversion) {
    args_vkCreateSamplerYcbcrConversion args = {device, pCreateInfo, pAllocator, pYcbcrConversion};
    return (VkResult)ask(C_vkCreateSamplerYcbcrConversion, &args, 1);
}
STUB void auto_vkDestroySamplerYcbcrConversion(VkDevice device, VkSamplerYcbcrConversion ycbcrConversion, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroySamplerYcbcrConversion args = {device, ycbcrConversion, pAllocator};
    struct object *old = (struct object *)ycbcrConversion;
    ask(C_vkDestroySamplerYcbcrConversion, &args, 0);
    drop(old);
}
STUB void auto_vkResetQueryPool(VkDevice device, VkQueryPool queryPool, uint32_t firstQuery, uint32_t queryCount) {
    args_vkResetQueryPool args = {device, queryPool, firstQuery, queryCount};
    ask(C_vkResetQueryPool, &args, 0);
}
STUB VkResult auto_vkGetSemaphoreCounterValue(VkDevice device, VkSemaphore semaphore, uint64_t* pValue) {
    args_vkGetSemaphoreCounterValue args = {device, semaphore, pValue};
    return (VkResult)ask(C_vkGetSemaphoreCounterValue, &args, 1);
}
STUB VkResult auto_vkWaitSemaphores(VkDevice device, const VkSemaphoreWaitInfo* pWaitInfo, uint64_t timeout) {
    args_vkWaitSemaphores args = {device, pWaitInfo, timeout};
    return (VkResult)ask(C_vkWaitSemaphores, &args, 1);
}
STUB VkResult auto_vkSignalSemaphore(VkDevice device, const VkSemaphoreSignalInfo* pSignalInfo) {
    args_vkSignalSemaphore args = {device, pSignalInfo};
    return (VkResult)ask(C_vkSignalSemaphore, &args, 0);
}
STUB VkDeviceAddress auto_vkGetBufferDeviceAddress(VkDevice device, const VkBufferDeviceAddressInfo* pInfo) {
    args_vkGetBufferDeviceAddress args = {device, pInfo};
    return (VkDeviceAddress)ask(C_vkGetBufferDeviceAddress, &args, 1);
}
STUB uint64_t auto_vkGetBufferOpaqueCaptureAddress(VkDevice device, const VkBufferDeviceAddressInfo* pInfo) {
    args_vkGetBufferOpaqueCaptureAddress args = {device, pInfo};
    return (uint64_t)ask(C_vkGetBufferOpaqueCaptureAddress, &args, 1);
}
STUB uint64_t auto_vkGetDeviceMemoryOpaqueCaptureAddress(VkDevice device, const VkDeviceMemoryOpaqueCaptureAddressInfo* pInfo) {
    args_vkGetDeviceMemoryOpaqueCaptureAddress args = {device, pInfo};
    return (uint64_t)ask(C_vkGetDeviceMemoryOpaqueCaptureAddress, &args, 1);
}
STUB void auto_vkCmdDrawIndirectCount(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset, VkBuffer countBuffer, VkDeviceSize countBufferOffset, uint32_t maxDrawCount, uint32_t stride) {
    args_vkCmdDrawIndirectCount args = {commandBuffer, buffer, offset, countBuffer, countBufferOffset, maxDrawCount, stride};
    ask(C_vkCmdDrawIndirectCount, &args, 0);
}
STUB void auto_vkCmdDrawIndexedIndirectCount(VkCommandBuffer commandBuffer, VkBuffer buffer, VkDeviceSize offset, VkBuffer countBuffer, VkDeviceSize countBufferOffset, uint32_t maxDrawCount, uint32_t stride) {
    args_vkCmdDrawIndexedIndirectCount args = {commandBuffer, buffer, offset, countBuffer, countBufferOffset, maxDrawCount, stride};
    ask(C_vkCmdDrawIndexedIndirectCount, &args, 0);
}
STUB VkResult auto_vkCreateRenderPass2(VkDevice device, const VkRenderPassCreateInfo2* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkRenderPass* pRenderPass) {
    args_vkCreateRenderPass2 args = {device, pCreateInfo, pAllocator, pRenderPass};
    return (VkResult)ask(C_vkCreateRenderPass2, &args, 0);
}
STUB void auto_vkCmdBeginRenderPass2(VkCommandBuffer commandBuffer, const VkRenderPassBeginInfo* pRenderPassBegin, const VkSubpassBeginInfo* pSubpassBeginInfo) {
    args_vkCmdBeginRenderPass2 args = {commandBuffer, pRenderPassBegin, pSubpassBeginInfo};
    ask(C_vkCmdBeginRenderPass2, &args, 0);
}
STUB void auto_vkCmdNextSubpass2(VkCommandBuffer commandBuffer, const VkSubpassBeginInfo* pSubpassBeginInfo, const VkSubpassEndInfo* pSubpassEndInfo) {
    args_vkCmdNextSubpass2 args = {commandBuffer, pSubpassBeginInfo, pSubpassEndInfo};
    ask(C_vkCmdNextSubpass2, &args, 0);
}
STUB void auto_vkCmdEndRenderPass2(VkCommandBuffer commandBuffer, const VkSubpassEndInfo* pSubpassEndInfo) {
    args_vkCmdEndRenderPass2 args = {commandBuffer, pSubpassEndInfo};
    ask(C_vkCmdEndRenderPass2, &args, 0);
}
STUB VkResult auto_vkGetPhysicalDeviceToolProperties(VkPhysicalDevice physicalDevice, uint32_t* pToolCount, VkPhysicalDeviceToolProperties* pToolProperties) {
    args_vkGetPhysicalDeviceToolProperties args = {physicalDevice, pToolCount, pToolProperties};
    return (VkResult)ask(C_vkGetPhysicalDeviceToolProperties, &args, 1);
}
STUB VkResult auto_vkCreatePrivateDataSlot(VkDevice device, const VkPrivateDataSlotCreateInfo* pCreateInfo, const VkAllocationCallbacks* pAllocator, VkPrivateDataSlot* pPrivateDataSlot) {
    args_vkCreatePrivateDataSlot args = {device, pCreateInfo, pAllocator, pPrivateDataSlot};
    return (VkResult)ask(C_vkCreatePrivateDataSlot, &args, 1);
}
STUB void auto_vkDestroyPrivateDataSlot(VkDevice device, VkPrivateDataSlot privateDataSlot, const VkAllocationCallbacks* pAllocator) {
    args_vkDestroyPrivateDataSlot args = {device, privateDataSlot, pAllocator};
    struct object *old = (struct object *)privateDataSlot;
    ask(C_vkDestroyPrivateDataSlot, &args, 0);
    drop(old);
}
STUB VkResult auto_vkSetPrivateData(VkDevice device, VkObjectType objectType, uint64_t objectHandle, VkPrivateDataSlot privateDataSlot, uint64_t data) {
    args_vkSetPrivateData args = {device, objectType, objectHandle, privateDataSlot, data};
    return (VkResult)ask(C_vkSetPrivateData, &args, 0);
}
STUB void auto_vkGetPrivateData(VkDevice device, VkObjectType objectType, uint64_t objectHandle, VkPrivateDataSlot privateDataSlot, uint64_t* pData) {
    args_vkGetPrivateData args = {device, objectType, objectHandle, privateDataSlot, pData};
    ask(C_vkGetPrivateData, &args, 1);
}
STUB void auto_vkCmdPipelineBarrier2(VkCommandBuffer commandBuffer, const VkDependencyInfo* pDependencyInfo) {
    args_vkCmdPipelineBarrier2 args = {commandBuffer, pDependencyInfo};
    ask(C_vkCmdPipelineBarrier2, &args, 0);
}
STUB void auto_vkCmdWriteTimestamp2(VkCommandBuffer commandBuffer, VkPipelineStageFlags2 stage, VkQueryPool queryPool, uint32_t query) {
    args_vkCmdWriteTimestamp2 args = {commandBuffer, stage, queryPool, query};
    ask(C_vkCmdWriteTimestamp2, &args, 0);
}
STUB VkResult auto_vkQueueSubmit2(VkQueue queue, uint32_t submitCount, const VkSubmitInfo2* pSubmits, VkFence fence) {
    args_vkQueueSubmit2 args = {queue, submitCount, pSubmits, fence};
    return (VkResult)ask(C_vkQueueSubmit2, &args, 0);
}
STUB void auto_vkCmdCopyBuffer2(VkCommandBuffer commandBuffer, const VkCopyBufferInfo2* pCopyBufferInfo) {
    args_vkCmdCopyBuffer2 args = {commandBuffer, pCopyBufferInfo};
    ask(C_vkCmdCopyBuffer2, &args, 0);
}
STUB void auto_vkCmdCopyImage2(VkCommandBuffer commandBuffer, const VkCopyImageInfo2* pCopyImageInfo) {
    args_vkCmdCopyImage2 args = {commandBuffer, pCopyImageInfo};
    ask(C_vkCmdCopyImage2, &args, 0);
}
STUB void auto_vkCmdCopyBufferToImage2(VkCommandBuffer commandBuffer, const VkCopyBufferToImageInfo2* pCopyBufferToImageInfo) {
    args_vkCmdCopyBufferToImage2 args = {commandBuffer, pCopyBufferToImageInfo};
    ask(C_vkCmdCopyBufferToImage2, &args, 0);
}
STUB void auto_vkCmdCopyImageToBuffer2(VkCommandBuffer commandBuffer, const VkCopyImageToBufferInfo2* pCopyImageToBufferInfo) {
    args_vkCmdCopyImageToBuffer2 args = {commandBuffer, pCopyImageToBufferInfo};
    ask(C_vkCmdCopyImageToBuffer2, &args, 0);
}
STUB void auto_vkGetDeviceBufferMemoryRequirements(VkDevice device, const VkDeviceBufferMemoryRequirements* pInfo, VkMemoryRequirements2* pMemoryRequirements) {
    args_vkGetDeviceBufferMemoryRequirements args = {device, pInfo, pMemoryRequirements};
    ask(C_vkGetDeviceBufferMemoryRequirements, &args, 1);
}
STUB void auto_vkGetDeviceImageMemoryRequirements(VkDevice device, const VkDeviceImageMemoryRequirements* pInfo, VkMemoryRequirements2* pMemoryRequirements) {
    args_vkGetDeviceImageMemoryRequirements args = {device, pInfo, pMemoryRequirements};
    ask(C_vkGetDeviceImageMemoryRequirements, &args, 1);
}
STUB void auto_vkGetDeviceImageSparseMemoryRequirements(VkDevice device, const VkDeviceImageMemoryRequirements* pInfo, uint32_t* pSparseMemoryRequirementCount, VkSparseImageMemoryRequirements2* pSparseMemoryRequirements) {
    args_vkGetDeviceImageSparseMemoryRequirements args = {device, pInfo, pSparseMemoryRequirementCount, pSparseMemoryRequirements};
    ask(C_vkGetDeviceImageSparseMemoryRequirements, &args, 1);
}
STUB void auto_vkCmdSetEvent2(VkCommandBuffer commandBuffer, VkEvent event, const VkDependencyInfo* pDependencyInfo) {
    args_vkCmdSetEvent2 args = {commandBuffer, event, pDependencyInfo};
    ask(C_vkCmdSetEvent2, &args, 0);
}
STUB void auto_vkCmdResetEvent2(VkCommandBuffer commandBuffer, VkEvent event, VkPipelineStageFlags2 stageMask) {
    args_vkCmdResetEvent2 args = {commandBuffer, event, stageMask};
    ask(C_vkCmdResetEvent2, &args, 0);
}
STUB void auto_vkCmdWaitEvents2(VkCommandBuffer commandBuffer, uint32_t eventCount, const VkEvent* pEvents, const VkDependencyInfo* pDependencyInfos) {
    args_vkCmdWaitEvents2 args = {commandBuffer, eventCount, pEvents, pDependencyInfos};
    ask(C_vkCmdWaitEvents2, &args, 0);
}
STUB void auto_vkCmdBlitImage2(VkCommandBuffer commandBuffer, const VkBlitImageInfo2* pBlitImageInfo) {
    args_vkCmdBlitImage2 args = {commandBuffer, pBlitImageInfo};
    ask(C_vkCmdBlitImage2, &args, 0);
}
STUB void auto_vkCmdResolveImage2(VkCommandBuffer commandBuffer, const VkResolveImageInfo2* pResolveImageInfo) {
    args_vkCmdResolveImage2 args = {commandBuffer, pResolveImageInfo};
    ask(C_vkCmdResolveImage2, &args, 0);
}
STUB void auto_vkCmdBeginRendering(VkCommandBuffer commandBuffer, const VkRenderingInfo* pRenderingInfo) {
    args_vkCmdBeginRendering args = {commandBuffer, pRenderingInfo};
    ask(C_vkCmdBeginRendering, &args, 0);
}
STUB void auto_vkCmdEndRendering(VkCommandBuffer commandBuffer) {
    args_vkCmdEndRendering args = {commandBuffer};
    ask(C_vkCmdEndRendering, &args, 0);
}
STUB void auto_vkCmdSetCullMode(VkCommandBuffer commandBuffer, VkCullModeFlags cullMode) {
    args_vkCmdSetCullMode args = {commandBuffer, cullMode};
    ask(C_vkCmdSetCullMode, &args, 0);
}
STUB void auto_vkCmdSetFrontFace(VkCommandBuffer commandBuffer, VkFrontFace frontFace) {
    args_vkCmdSetFrontFace args = {commandBuffer, frontFace};
    ask(C_vkCmdSetFrontFace, &args, 0);
}
STUB void auto_vkCmdSetPrimitiveTopology(VkCommandBuffer commandBuffer, VkPrimitiveTopology primitiveTopology) {
    args_vkCmdSetPrimitiveTopology args = {commandBuffer, primitiveTopology};
    ask(C_vkCmdSetPrimitiveTopology, &args, 0);
}
STUB void auto_vkCmdSetViewportWithCount(VkCommandBuffer commandBuffer, uint32_t viewportCount, const VkViewport* pViewports) {
    args_vkCmdSetViewportWithCount args = {commandBuffer, viewportCount, pViewports};
    ask(C_vkCmdSetViewportWithCount, &args, 0);
}
STUB void auto_vkCmdSetScissorWithCount(VkCommandBuffer commandBuffer, uint32_t scissorCount, const VkRect2D* pScissors) {
    args_vkCmdSetScissorWithCount args = {commandBuffer, scissorCount, pScissors};
    ask(C_vkCmdSetScissorWithCount, &args, 0);
}
STUB void auto_vkCmdBindVertexBuffers2(VkCommandBuffer commandBuffer, uint32_t firstBinding, uint32_t bindingCount, const VkBuffer* pBuffers, const VkDeviceSize* pOffsets, const VkDeviceSize* pSizes, const VkDeviceSize* pStrides) {
    args_vkCmdBindVertexBuffers2 args = {commandBuffer, firstBinding, bindingCount, pBuffers, pOffsets, pSizes, pStrides};
    ask(C_vkCmdBindVertexBuffers2, &args, 0);
}
STUB void auto_vkCmdSetDepthTestEnable(VkCommandBuffer commandBuffer, VkBool32 depthTestEnable) {
    args_vkCmdSetDepthTestEnable args = {commandBuffer, depthTestEnable};
    ask(C_vkCmdSetDepthTestEnable, &args, 0);
}
STUB void auto_vkCmdSetDepthWriteEnable(VkCommandBuffer commandBuffer, VkBool32 depthWriteEnable) {
    args_vkCmdSetDepthWriteEnable args = {commandBuffer, depthWriteEnable};
    ask(C_vkCmdSetDepthWriteEnable, &args, 0);
}
STUB void auto_vkCmdSetDepthCompareOp(VkCommandBuffer commandBuffer, VkCompareOp depthCompareOp) {
    args_vkCmdSetDepthCompareOp args = {commandBuffer, depthCompareOp};
    ask(C_vkCmdSetDepthCompareOp, &args, 0);
}
STUB void auto_vkCmdSetDepthBoundsTestEnable(VkCommandBuffer commandBuffer, VkBool32 depthBoundsTestEnable) {
    args_vkCmdSetDepthBoundsTestEnable args = {commandBuffer, depthBoundsTestEnable};
    ask(C_vkCmdSetDepthBoundsTestEnable, &args, 0);
}
STUB void auto_vkCmdSetStencilTestEnable(VkCommandBuffer commandBuffer, VkBool32 stencilTestEnable) {
    args_vkCmdSetStencilTestEnable args = {commandBuffer, stencilTestEnable};
    ask(C_vkCmdSetStencilTestEnable, &args, 0);
}
STUB void auto_vkCmdSetStencilOp(VkCommandBuffer commandBuffer, VkStencilFaceFlags faceMask, VkStencilOp failOp, VkStencilOp passOp, VkStencilOp depthFailOp, VkCompareOp compareOp) {
    args_vkCmdSetStencilOp args = {commandBuffer, faceMask, failOp, passOp, depthFailOp, compareOp};
    ask(C_vkCmdSetStencilOp, &args, 0);
}
STUB void auto_vkCmdSetRasterizerDiscardEnable(VkCommandBuffer commandBuffer, VkBool32 rasterizerDiscardEnable) {
    args_vkCmdSetRasterizerDiscardEnable args = {commandBuffer, rasterizerDiscardEnable};
    ask(C_vkCmdSetRasterizerDiscardEnable, &args, 0);
}
STUB void auto_vkCmdSetDepthBiasEnable(VkCommandBuffer commandBuffer, VkBool32 depthBiasEnable) {
    args_vkCmdSetDepthBiasEnable args = {commandBuffer, depthBiasEnable};
    ask(C_vkCmdSetDepthBiasEnable, &args, 0);
}
STUB void auto_vkCmdSetPrimitiveRestartEnable(VkCommandBuffer commandBuffer, VkBool32 primitiveRestartEnable) {
    args_vkCmdSetPrimitiveRestartEnable args = {commandBuffer, primitiveRestartEnable};
    ask(C_vkCmdSetPrimitiveRestartEnable, &args, 0);
}
STUB void auto_vkCmdSetDepthClampEnableEXT(VkCommandBuffer commandBuffer, VkBool32 depthClampEnable) {
    args_vkCmdSetDepthClampEnableEXT args = {commandBuffer, depthClampEnable};
    ask(C_vkCmdSetDepthClampEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetPolygonModeEXT(VkCommandBuffer commandBuffer, VkPolygonMode polygonMode) {
    args_vkCmdSetPolygonModeEXT args = {commandBuffer, polygonMode};
    ask(C_vkCmdSetPolygonModeEXT, &args, 0);
}
STUB void auto_vkCmdSetRasterizationSamplesEXT(VkCommandBuffer commandBuffer, VkSampleCountFlagBits rasterizationSamples) {
    args_vkCmdSetRasterizationSamplesEXT args = {commandBuffer, rasterizationSamples};
    ask(C_vkCmdSetRasterizationSamplesEXT, &args, 0);
}
STUB void auto_vkCmdSetSampleMaskEXT(VkCommandBuffer commandBuffer, VkSampleCountFlagBits samples, const VkSampleMask* pSampleMask) {
    args_vkCmdSetSampleMaskEXT args = {commandBuffer, samples, pSampleMask};
    ask(C_vkCmdSetSampleMaskEXT, &args, 0);
}
STUB void auto_vkCmdSetAlphaToCoverageEnableEXT(VkCommandBuffer commandBuffer, VkBool32 alphaToCoverageEnable) {
    args_vkCmdSetAlphaToCoverageEnableEXT args = {commandBuffer, alphaToCoverageEnable};
    ask(C_vkCmdSetAlphaToCoverageEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetAlphaToOneEnableEXT(VkCommandBuffer commandBuffer, VkBool32 alphaToOneEnable) {
    args_vkCmdSetAlphaToOneEnableEXT args = {commandBuffer, alphaToOneEnable};
    ask(C_vkCmdSetAlphaToOneEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetLogicOpEnableEXT(VkCommandBuffer commandBuffer, VkBool32 logicOpEnable) {
    args_vkCmdSetLogicOpEnableEXT args = {commandBuffer, logicOpEnable};
    ask(C_vkCmdSetLogicOpEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetColorBlendEnableEXT(VkCommandBuffer commandBuffer, uint32_t firstAttachment, uint32_t attachmentCount, const VkBool32* pColorBlendEnables) {
    args_vkCmdSetColorBlendEnableEXT args = {commandBuffer, firstAttachment, attachmentCount, pColorBlendEnables};
    ask(C_vkCmdSetColorBlendEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetColorBlendEquationEXT(VkCommandBuffer commandBuffer, uint32_t firstAttachment, uint32_t attachmentCount, const VkColorBlendEquationEXT* pColorBlendEquations) {
    args_vkCmdSetColorBlendEquationEXT args = {commandBuffer, firstAttachment, attachmentCount, pColorBlendEquations};
    ask(C_vkCmdSetColorBlendEquationEXT, &args, 0);
}
STUB void auto_vkCmdSetColorWriteMaskEXT(VkCommandBuffer commandBuffer, uint32_t firstAttachment, uint32_t attachmentCount, const VkColorComponentFlags* pColorWriteMasks) {
    args_vkCmdSetColorWriteMaskEXT args = {commandBuffer, firstAttachment, attachmentCount, pColorWriteMasks};
    ask(C_vkCmdSetColorWriteMaskEXT, &args, 0);
}
STUB void auto_vkCmdSetTessellationDomainOriginEXT(VkCommandBuffer commandBuffer, VkTessellationDomainOrigin domainOrigin) {
    args_vkCmdSetTessellationDomainOriginEXT args = {commandBuffer, domainOrigin};
    ask(C_vkCmdSetTessellationDomainOriginEXT, &args, 0);
}
STUB void auto_vkCmdSetSampleLocationsEnableEXT(VkCommandBuffer commandBuffer, VkBool32 sampleLocationsEnable) {
    args_vkCmdSetSampleLocationsEnableEXT args = {commandBuffer, sampleLocationsEnable};
    ask(C_vkCmdSetSampleLocationsEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetLineRasterizationModeEXT(VkCommandBuffer commandBuffer, VkLineRasterizationModeEXT lineRasterizationMode) {
    args_vkCmdSetLineRasterizationModeEXT args = {commandBuffer, lineRasterizationMode};
    ask(C_vkCmdSetLineRasterizationModeEXT, &args, 0);
}
STUB void auto_vkCmdSetLineStippleEnableEXT(VkCommandBuffer commandBuffer, VkBool32 stippledLineEnable) {
    args_vkCmdSetLineStippleEnableEXT args = {commandBuffer, stippledLineEnable};
    ask(C_vkCmdSetLineStippleEnableEXT, &args, 0);
}
STUB void auto_vkCmdSetDepthClipNegativeOneToOneEXT(VkCommandBuffer commandBuffer, VkBool32 negativeOneToOne) {
    args_vkCmdSetDepthClipNegativeOneToOneEXT args = {commandBuffer, negativeOneToOne};
    ask(C_vkCmdSetDepthClipNegativeOneToOneEXT, &args, 0);
}
STUB void auto_vkCmdSetSampleLocationsEXT(VkCommandBuffer commandBuffer, const VkSampleLocationsInfoEXT* pSampleLocationsInfo) {
    args_vkCmdSetSampleLocationsEXT args = {commandBuffer, pSampleLocationsInfo};
    ask(C_vkCmdSetSampleLocationsEXT, &args, 0);
}
STUB void auto_vkGetPhysicalDeviceMultisamplePropertiesEXT(VkPhysicalDevice physicalDevice, VkSampleCountFlagBits samples, VkMultisamplePropertiesEXT* pMultisampleProperties) {
    args_vkGetPhysicalDeviceMultisamplePropertiesEXT args = {physicalDevice, samples, pMultisampleProperties};
    ask(C_vkGetPhysicalDeviceMultisamplePropertiesEXT, &args, 1);
}
STUB VkResult auto_vkGetMemoryHostPointerPropertiesEXT(VkDevice device, VkExternalMemoryHandleTypeFlagBits handleType, const void* pHostPointer, VkMemoryHostPointerPropertiesEXT* pMemoryHostPointerProperties) {
    args_vkGetMemoryHostPointerPropertiesEXT args = {device, handleType, pHostPointer, pMemoryHostPointerProperties};
    return (VkResult)ask(C_vkGetMemoryHostPointerPropertiesEXT, &args, 1);
}
#define STUB_NAMES(X) \
    X("vkCreateInstance", vkCreateInstance, 0) \
    X("vkDestroyInstance", vkDestroyInstance, 1) \
    X("vkEnumeratePhysicalDevices", vkEnumeratePhysicalDevices, 1) \
    X("vkGetPhysicalDeviceFeatures", auto_vkGetPhysicalDeviceFeatures, 2) \
    X("vkGetPhysicalDeviceFormatProperties", auto_vkGetPhysicalDeviceFormatProperties, 2) \
    X("vkGetPhysicalDeviceImageFormatProperties", auto_vkGetPhysicalDeviceImageFormatProperties, 2) \
    X("vkGetPhysicalDeviceProperties", vkGetPhysicalDeviceProperties, 2) \
    X("vkGetPhysicalDeviceQueueFamilyProperties", auto_vkGetPhysicalDeviceQueueFamilyProperties, 2) \
    X("vkGetPhysicalDeviceMemoryProperties", vkGetPhysicalDeviceMemoryProperties, 2) \
    X("vkCreateDevice", vkCreateDevice, 2) \
    X("vkDestroyDevice", vkDestroyDevice, 3) \
    X("vkEnumerateInstanceExtensionProperties", vkEnumerateInstanceExtensionProperties, 0) \
    X("vkEnumerateDeviceExtensionProperties", vkEnumerateDeviceExtensionProperties, 2) \
    X("vkEnumerateInstanceLayerProperties", vkEnumerateInstanceLayerProperties, 0) \
    X("vkEnumerateDeviceLayerProperties", vkEnumerateDeviceLayerProperties, 2) \
    X("vkGetDeviceQueue", vkGetDeviceQueue, 3) \
    X("vkQueueSubmit", vkQueueSubmit, 3) \
    X("vkQueueWaitIdle", vkQueueWaitIdle, 3) \
    X("vkDeviceWaitIdle", vkDeviceWaitIdle, 3) \
    X("vkAllocateMemory", vkAllocateMemory, 3) \
    X("vkFreeMemory", vkFreeMemory, 3) \
    X("vkMapMemory", vkMapMemory, 3) \
    X("vkUnmapMemory", vkUnmapMemory, 3) \
    X("vkFlushMappedMemoryRanges", vkFlushMappedMemoryRanges, 3) \
    X("vkInvalidateMappedMemoryRanges", vkInvalidateMappedMemoryRanges, 3) \
    X("vkGetDeviceMemoryCommitment", auto_vkGetDeviceMemoryCommitment, 3) \
    X("vkBindBufferMemory", vkBindBufferMemory, 3) \
    X("vkBindImageMemory", vkBindImageMemory, 3) \
    X("vkGetBufferMemoryRequirements", auto_vkGetBufferMemoryRequirements, 3) \
    X("vkGetImageMemoryRequirements", auto_vkGetImageMemoryRequirements, 3) \
    X("vkGetImageSparseMemoryRequirements", auto_vkGetImageSparseMemoryRequirements, 3) \
    X("vkGetPhysicalDeviceSparseImageFormatProperties", auto_vkGetPhysicalDeviceSparseImageFormatProperties, 2) \
    X("vkQueueBindSparse", auto_vkQueueBindSparse, 3) \
    X("vkCreateFence", auto_vkCreateFence, 3) \
    X("vkDestroyFence", auto_vkDestroyFence, 3) \
    X("vkResetFences", auto_vkResetFences, 3) \
    X("vkGetFenceStatus", vkGetFenceStatus, 3) \
    X("vkWaitForFences", vkWaitForFences, 3) \
    X("vkCreateSemaphore", auto_vkCreateSemaphore, 3) \
    X("vkDestroySemaphore", auto_vkDestroySemaphore, 3) \
    X("vkCreateQueryPool", auto_vkCreateQueryPool, 3) \
    X("vkDestroyQueryPool", auto_vkDestroyQueryPool, 3) \
    X("vkGetQueryPoolResults", auto_vkGetQueryPoolResults, 3) \
    X("vkCreateBuffer", vkCreateBuffer, 3) \
    X("vkDestroyBuffer", auto_vkDestroyBuffer, 3) \
    X("vkCreateImage", auto_vkCreateImage, 3) \
    X("vkDestroyImage", auto_vkDestroyImage, 3) \
    X("vkGetImageSubresourceLayout", auto_vkGetImageSubresourceLayout, 3) \
    X("vkCreateImageView", auto_vkCreateImageView, 3) \
    X("vkDestroyImageView", auto_vkDestroyImageView, 3) \
    X("vkCreateCommandPool", auto_vkCreateCommandPool, 3) \
    X("vkDestroyCommandPool", vkDestroyCommandPool, 3) \
    X("vkResetCommandPool", auto_vkResetCommandPool, 3) \
    X("vkAllocateCommandBuffers", vkAllocateCommandBuffers, 3) \
    X("vkFreeCommandBuffers", vkFreeCommandBuffers, 3) \
    X("vkBeginCommandBuffer", vkBeginCommandBuffer, 3) \
    X("vkEndCommandBuffer", auto_vkEndCommandBuffer, 3) \
    X("vkResetCommandBuffer", auto_vkResetCommandBuffer, 3) \
    X("vkCmdCopyBuffer", auto_vkCmdCopyBuffer, 3) \
    X("vkCmdCopyImage", auto_vkCmdCopyImage, 3) \
    X("vkCmdCopyBufferToImage", auto_vkCmdCopyBufferToImage, 3) \
    X("vkCmdCopyImageToBuffer", auto_vkCmdCopyImageToBuffer, 3) \
    X("vkCmdUpdateBuffer", auto_vkCmdUpdateBuffer, 3) \
    X("vkCmdFillBuffer", auto_vkCmdFillBuffer, 3) \
    X("vkCmdPipelineBarrier", auto_vkCmdPipelineBarrier, 3) \
    X("vkCmdBeginQuery", auto_vkCmdBeginQuery, 3) \
    X("vkCmdEndQuery", auto_vkCmdEndQuery, 3) \
    X("vkCmdResetQueryPool", auto_vkCmdResetQueryPool, 3) \
    X("vkCmdWriteTimestamp", auto_vkCmdWriteTimestamp, 3) \
    X("vkCmdCopyQueryPoolResults", auto_vkCmdCopyQueryPoolResults, 3) \
    X("vkCmdExecuteCommands", auto_vkCmdExecuteCommands, 3) \
    X("vkCreateEvent", auto_vkCreateEvent, 3) \
    X("vkDestroyEvent", auto_vkDestroyEvent, 3) \
    X("vkGetEventStatus", vkGetEventStatus, 3) \
    X("vkSetEvent", vkSetEvent, 3) \
    X("vkResetEvent", auto_vkResetEvent, 3) \
    X("vkCreateBufferView", auto_vkCreateBufferView, 3) \
    X("vkDestroyBufferView", auto_vkDestroyBufferView, 3) \
    X("vkCreateShaderModule", auto_vkCreateShaderModule, 3) \
    X("vkDestroyShaderModule", auto_vkDestroyShaderModule, 3) \
    X("vkCreatePipelineCache", auto_vkCreatePipelineCache, 3) \
    X("vkDestroyPipelineCache", auto_vkDestroyPipelineCache, 3) \
    X("vkGetPipelineCacheData", auto_vkGetPipelineCacheData, 3) \
    X("vkMergePipelineCaches", auto_vkMergePipelineCaches, 3) \
    X("vkCreateComputePipelines", auto_vkCreateComputePipelines, 3) \
    X("vkDestroyPipeline", auto_vkDestroyPipeline, 3) \
    X("vkCreatePipelineLayout", auto_vkCreatePipelineLayout, 3) \
    X("vkDestroyPipelineLayout", auto_vkDestroyPipelineLayout, 3) \
    X("vkCreateSampler", auto_vkCreateSampler, 3) \
    X("vkDestroySampler", auto_vkDestroySampler, 3) \
    X("vkCreateDescriptorSetLayout", auto_vkCreateDescriptorSetLayout, 3) \
    X("vkDestroyDescriptorSetLayout", auto_vkDestroyDescriptorSetLayout, 3) \
    X("vkCreateDescriptorPool", auto_vkCreateDescriptorPool, 3) \
    X("vkDestroyDescriptorPool", vkDestroyDescriptorPool, 3) \
    X("vkResetDescriptorPool", vkResetDescriptorPool, 3) \
    X("vkAllocateDescriptorSets", vkAllocateDescriptorSets, 3) \
    X("vkFreeDescriptorSets", vkFreeDescriptorSets, 3) \
    X("vkUpdateDescriptorSets", auto_vkUpdateDescriptorSets, 3) \
    X("vkCmdBindPipeline", auto_vkCmdBindPipeline, 3) \
    X("vkCmdBindDescriptorSets", auto_vkCmdBindDescriptorSets, 3) \
    X("vkCmdClearColorImage", auto_vkCmdClearColorImage, 3) \
    X("vkCmdDispatch", auto_vkCmdDispatch, 3) \
    X("vkCmdDispatchIndirect", auto_vkCmdDispatchIndirect, 3) \
    X("vkCmdSetEvent", auto_vkCmdSetEvent, 3) \
    X("vkCmdResetEvent", auto_vkCmdResetEvent, 3) \
    X("vkCmdWaitEvents", auto_vkCmdWaitEvents, 3) \
    X("vkCmdPushConstants", auto_vkCmdPushConstants, 3) \
    X("vkCreateGraphicsPipelines", auto_vkCreateGraphicsPipelines, 3) \
    X("vkCreateFramebuffer", auto_vkCreateFramebuffer, 3) \
    X("vkDestroyFramebuffer", auto_vkDestroyFramebuffer, 3) \
    X("vkCreateRenderPass", auto_vkCreateRenderPass, 3) \
    X("vkDestroyRenderPass", auto_vkDestroyRenderPass, 3) \
    X("vkGetRenderAreaGranularity", auto_vkGetRenderAreaGranularity, 3) \
    X("vkCmdSetViewport", auto_vkCmdSetViewport, 3) \
    X("vkCmdSetScissor", auto_vkCmdSetScissor, 3) \
    X("vkCmdSetLineWidth", auto_vkCmdSetLineWidth, 3) \
    X("vkCmdSetDepthBias", auto_vkCmdSetDepthBias, 3) \
    X("vkCmdSetBlendConstants", auto_vkCmdSetBlendConstants, 3) \
    X("vkCmdSetDepthBounds", auto_vkCmdSetDepthBounds, 3) \
    X("vkCmdSetStencilCompareMask", auto_vkCmdSetStencilCompareMask, 3) \
    X("vkCmdSetStencilWriteMask", auto_vkCmdSetStencilWriteMask, 3) \
    X("vkCmdSetStencilReference", auto_vkCmdSetStencilReference, 3) \
    X("vkCmdBindIndexBuffer", auto_vkCmdBindIndexBuffer, 3) \
    X("vkCmdBindVertexBuffers", auto_vkCmdBindVertexBuffers, 3) \
    X("vkCmdDraw", auto_vkCmdDraw, 3) \
    X("vkCmdDrawIndexed", auto_vkCmdDrawIndexed, 3) \
    X("vkCmdDrawIndirect", auto_vkCmdDrawIndirect, 3) \
    X("vkCmdDrawIndexedIndirect", auto_vkCmdDrawIndexedIndirect, 3) \
    X("vkCmdBlitImage", auto_vkCmdBlitImage, 3) \
    X("vkCmdClearDepthStencilImage", auto_vkCmdClearDepthStencilImage, 3) \
    X("vkCmdClearAttachments", auto_vkCmdClearAttachments, 3) \
    X("vkCmdResolveImage", auto_vkCmdResolveImage, 3) \
    X("vkCmdBeginRenderPass", auto_vkCmdBeginRenderPass, 3) \
    X("vkCmdNextSubpass", auto_vkCmdNextSubpass, 3) \
    X("vkCmdEndRenderPass", auto_vkCmdEndRenderPass, 3) \
    X("vkEnumerateInstanceVersion", vkEnumerateInstanceVersion, 0) \
    X("vkBindBufferMemory2", vkBindBufferMemory2, 3) \
    X("vkBindImageMemory2", vkBindImageMemory2, 3) \
    X("vkGetDeviceGroupPeerMemoryFeatures", auto_vkGetDeviceGroupPeerMemoryFeatures, 3) \
    X("vkCmdSetDeviceMask", auto_vkCmdSetDeviceMask, 3) \
    X("vkEnumeratePhysicalDeviceGroups", vkEnumeratePhysicalDeviceGroups, 1) \
    X("vkGetImageMemoryRequirements2", auto_vkGetImageMemoryRequirements2, 3) \
    X("vkGetBufferMemoryRequirements2", auto_vkGetBufferMemoryRequirements2, 3) \
    X("vkGetImageSparseMemoryRequirements2", auto_vkGetImageSparseMemoryRequirements2, 3) \
    X("vkGetPhysicalDeviceFeatures2", auto_vkGetPhysicalDeviceFeatures2, 2) \
    X("vkGetPhysicalDeviceProperties2", vkGetPhysicalDeviceProperties2, 2) \
    X("vkGetPhysicalDeviceFormatProperties2", auto_vkGetPhysicalDeviceFormatProperties2, 2) \
    X("vkGetPhysicalDeviceImageFormatProperties2", auto_vkGetPhysicalDeviceImageFormatProperties2, 2) \
    X("vkGetPhysicalDeviceQueueFamilyProperties2", auto_vkGetPhysicalDeviceQueueFamilyProperties2, 2) \
    X("vkGetPhysicalDeviceMemoryProperties2", vkGetPhysicalDeviceMemoryProperties2, 2) \
    X("vkGetPhysicalDeviceSparseImageFormatProperties2", auto_vkGetPhysicalDeviceSparseImageFormatProperties2, 2) \
    X("vkTrimCommandPool", auto_vkTrimCommandPool, 3) \
    X("vkGetDeviceQueue2", vkGetDeviceQueue2, 3) \
    X("vkGetPhysicalDeviceExternalBufferProperties", vkGetPhysicalDeviceExternalBufferProperties, 2) \
    X("vkGetPhysicalDeviceExternalFenceProperties", vkGetPhysicalDeviceExternalFenceProperties, 2) \
    X("vkGetPhysicalDeviceExternalSemaphoreProperties", vkGetPhysicalDeviceExternalSemaphoreProperties, 2) \
    X("vkCmdDispatchBase", auto_vkCmdDispatchBase, 3) \
    X("vkCreateDescriptorUpdateTemplate", vkCreateDescriptorUpdateTemplate, 3) \
    X("vkDestroyDescriptorUpdateTemplate", vkDestroyDescriptorUpdateTemplate, 3) \
    X("vkUpdateDescriptorSetWithTemplate", vkUpdateDescriptorSetWithTemplate, 3) \
    X("vkGetDescriptorSetLayoutSupport", auto_vkGetDescriptorSetLayoutSupport, 3) \
    X("vkCreateSamplerYcbcrConversion", auto_vkCreateSamplerYcbcrConversion, 3) \
    X("vkDestroySamplerYcbcrConversion", auto_vkDestroySamplerYcbcrConversion, 3) \
    X("vkResetQueryPool", auto_vkResetQueryPool, 3) \
    X("vkGetSemaphoreCounterValue", vkGetSemaphoreCounterValue, 3) \
    X("vkWaitSemaphores", vkWaitSemaphores, 3) \
    X("vkSignalSemaphore", vkSignalSemaphore, 3) \
    X("vkGetBufferDeviceAddress", auto_vkGetBufferDeviceAddress, 3) \
    X("vkGetBufferOpaqueCaptureAddress", auto_vkGetBufferOpaqueCaptureAddress, 3) \
    X("vkGetDeviceMemoryOpaqueCaptureAddress", auto_vkGetDeviceMemoryOpaqueCaptureAddress, 3) \
    X("vkCmdDrawIndirectCount", auto_vkCmdDrawIndirectCount, 3) \
    X("vkCmdDrawIndexedIndirectCount", auto_vkCmdDrawIndexedIndirectCount, 3) \
    X("vkCreateRenderPass2", auto_vkCreateRenderPass2, 3) \
    X("vkCmdBeginRenderPass2", auto_vkCmdBeginRenderPass2, 3) \
    X("vkCmdNextSubpass2", auto_vkCmdNextSubpass2, 3) \
    X("vkCmdEndRenderPass2", auto_vkCmdEndRenderPass2, 3) \
    X("vkGetPhysicalDeviceToolProperties", vkGetPhysicalDeviceToolProperties, 2) \
    X("vkCreatePrivateDataSlot", auto_vkCreatePrivateDataSlot, 3) \
    X("vkDestroyPrivateDataSlot", auto_vkDestroyPrivateDataSlot, 3) \
    X("vkSetPrivateData", auto_vkSetPrivateData, 3) \
    X("vkGetPrivateData", auto_vkGetPrivateData, 3) \
    X("vkCmdPipelineBarrier2", auto_vkCmdPipelineBarrier2, 3) \
    X("vkCmdWriteTimestamp2", auto_vkCmdWriteTimestamp2, 3) \
    X("vkQueueSubmit2", vkQueueSubmit2, 3) \
    X("vkCmdCopyBuffer2", auto_vkCmdCopyBuffer2, 3) \
    X("vkCmdCopyImage2", auto_vkCmdCopyImage2, 3) \
    X("vkCmdCopyBufferToImage2", auto_vkCmdCopyBufferToImage2, 3) \
    X("vkCmdCopyImageToBuffer2", auto_vkCmdCopyImageToBuffer2, 3) \
    X("vkGetDeviceBufferMemoryRequirements", auto_vkGetDeviceBufferMemoryRequirements, 3) \
    X("vkGetDeviceImageMemoryRequirements", auto_vkGetDeviceImageMemoryRequirements, 3) \
    X("vkGetDeviceImageSparseMemoryRequirements", auto_vkGetDeviceImageSparseMemoryRequirements, 3) \
    X("vkCmdSetEvent2", auto_vkCmdSetEvent2, 3) \
    X("vkCmdResetEvent2", auto_vkCmdResetEvent2, 3) \
    X("vkCmdWaitEvents2", auto_vkCmdWaitEvents2, 3) \
    X("vkCmdBlitImage2", auto_vkCmdBlitImage2, 3) \
    X("vkCmdResolveImage2", auto_vkCmdResolveImage2, 3) \
    X("vkCmdBeginRendering", auto_vkCmdBeginRendering, 3) \
    X("vkCmdEndRendering", auto_vkCmdEndRendering, 3) \
    X("vkCmdSetCullMode", auto_vkCmdSetCullMode, 3) \
    X("vkCmdSetFrontFace", auto_vkCmdSetFrontFace, 3) \
    X("vkCmdSetPrimitiveTopology", auto_vkCmdSetPrimitiveTopology, 3) \
    X("vkCmdSetViewportWithCount", auto_vkCmdSetViewportWithCount, 3) \
    X("vkCmdSetScissorWithCount", auto_vkCmdSetScissorWithCount, 3) \
    X("vkCmdBindVertexBuffers2", auto_vkCmdBindVertexBuffers2, 3) \
    X("vkCmdSetDepthTestEnable", auto_vkCmdSetDepthTestEnable, 3) \
    X("vkCmdSetDepthWriteEnable", auto_vkCmdSetDepthWriteEnable, 3) \
    X("vkCmdSetDepthCompareOp", auto_vkCmdSetDepthCompareOp, 3) \
    X("vkCmdSetDepthBoundsTestEnable", auto_vkCmdSetDepthBoundsTestEnable, 3) \
    X("vkCmdSetStencilTestEnable", auto_vkCmdSetStencilTestEnable, 3) \
    X("vkCmdSetStencilOp", auto_vkCmdSetStencilOp, 3) \
    X("vkCmdSetRasterizerDiscardEnable", auto_vkCmdSetRasterizerDiscardEnable, 3) \
    X("vkCmdSetDepthBiasEnable", auto_vkCmdSetDepthBiasEnable, 3) \
    X("vkCmdSetPrimitiveRestartEnable", auto_vkCmdSetPrimitiveRestartEnable, 3) \
    X("vkCmdSetDepthClampEnableEXT", auto_vkCmdSetDepthClampEnableEXT, 3) \
    X("vkCmdSetPolygonModeEXT", auto_vkCmdSetPolygonModeEXT, 3) \
    X("vkCmdSetRasterizationSamplesEXT", auto_vkCmdSetRasterizationSamplesEXT, 3) \
    X("vkCmdSetSampleMaskEXT", auto_vkCmdSetSampleMaskEXT, 3) \
    X("vkCmdSetAlphaToCoverageEnableEXT", auto_vkCmdSetAlphaToCoverageEnableEXT, 3) \
    X("vkCmdSetAlphaToOneEnableEXT", auto_vkCmdSetAlphaToOneEnableEXT, 3) \
    X("vkCmdSetLogicOpEnableEXT", auto_vkCmdSetLogicOpEnableEXT, 3) \
    X("vkCmdSetColorBlendEnableEXT", auto_vkCmdSetColorBlendEnableEXT, 3) \
    X("vkCmdSetColorBlendEquationEXT", auto_vkCmdSetColorBlendEquationEXT, 3) \
    X("vkCmdSetColorWriteMaskEXT", auto_vkCmdSetColorWriteMaskEXT, 3) \
    X("vkCmdSetTessellationDomainOriginEXT", auto_vkCmdSetTessellationDomainOriginEXT, 3) \
    X("vkCmdSetSampleLocationsEnableEXT", auto_vkCmdSetSampleLocationsEnableEXT, 3) \
    X("vkCmdSetLineRasterizationModeEXT", auto_vkCmdSetLineRasterizationModeEXT, 3) \
    X("vkCmdSetLineStippleEnableEXT", auto_vkCmdSetLineStippleEnableEXT, 3) \
    X("vkCmdSetDepthClipNegativeOneToOneEXT", auto_vkCmdSetDepthClipNegativeOneToOneEXT, 3) \
    X("vkCmdSetSampleLocationsEXT", auto_vkCmdSetSampleLocationsEXT, 3) \
    X("vkGetPhysicalDeviceMultisamplePropertiesEXT", auto_vkGetPhysicalDeviceMultisamplePropertiesEXT, 2) \
    X("vkGetMemoryHostPointerPropertiesEXT", auto_vkGetMemoryHostPointerPropertiesEXT, 3) \
    X("vkResetQueryPoolEXT", auto_vkResetQueryPool, 3) \
    X("vkGetPhysicalDeviceFeatures2KHR", auto_vkGetPhysicalDeviceFeatures2, 2) \
    X("vkGetPhysicalDeviceProperties2KHR", vkGetPhysicalDeviceProperties2, 2) \
    X("vkGetPhysicalDeviceFormatProperties2KHR", auto_vkGetPhysicalDeviceFormatProperties2, 2) \
    X("vkGetPhysicalDeviceImageFormatProperties2KHR", auto_vkGetPhysicalDeviceImageFormatProperties2, 2) \
    X("vkGetPhysicalDeviceQueueFamilyProperties2KHR", auto_vkGetPhysicalDeviceQueueFamilyProperties2, 2) \
    X("vkGetPhysicalDeviceMemoryProperties2KHR", vkGetPhysicalDeviceMemoryProperties2, 2) \
    X("vkGetPhysicalDeviceSparseImageFormatProperties2KHR", auto_vkGetPhysicalDeviceSparseImageFormatProperties2, 2) \
    X("vkTrimCommandPoolKHR", auto_vkTrimCommandPool, 3) \
    X("vkGetPhysicalDeviceExternalBufferPropertiesKHR", vkGetPhysicalDeviceExternalBufferProperties, 2) \
    X("vkGetPhysicalDeviceExternalSemaphorePropertiesKHR", vkGetPhysicalDeviceExternalSemaphoreProperties, 2) \
    X("vkGetPhysicalDeviceExternalFencePropertiesKHR", vkGetPhysicalDeviceExternalFenceProperties, 2) \
    X("vkEnumeratePhysicalDeviceGroupsKHR", vkEnumeratePhysicalDeviceGroups, 1) \
    X("vkGetDeviceGroupPeerMemoryFeaturesKHR", auto_vkGetDeviceGroupPeerMemoryFeatures, 3) \
    X("vkBindBufferMemory2KHR", vkBindBufferMemory2, 3) \
    X("vkBindImageMemory2KHR", vkBindImageMemory2, 3) \
    X("vkCmdSetDeviceMaskKHR", auto_vkCmdSetDeviceMask, 3) \
    X("vkCmdDispatchBaseKHR", auto_vkCmdDispatchBase, 3) \
    X("vkCreateDescriptorUpdateTemplateKHR", vkCreateDescriptorUpdateTemplate, 3) \
    X("vkDestroyDescriptorUpdateTemplateKHR", vkDestroyDescriptorUpdateTemplate, 3) \
    X("vkUpdateDescriptorSetWithTemplateKHR", vkUpdateDescriptorSetWithTemplate, 3) \
    X("vkGetBufferMemoryRequirements2KHR", auto_vkGetBufferMemoryRequirements2, 3) \
    X("vkGetImageMemoryRequirements2KHR", auto_vkGetImageMemoryRequirements2, 3) \
    X("vkGetImageSparseMemoryRequirements2KHR", auto_vkGetImageSparseMemoryRequirements2, 3) \
    X("vkGetDeviceBufferMemoryRequirementsKHR", auto_vkGetDeviceBufferMemoryRequirements, 3) \
    X("vkGetDeviceImageMemoryRequirementsKHR", auto_vkGetDeviceImageMemoryRequirements, 3) \
    X("vkGetDeviceImageSparseMemoryRequirementsKHR", auto_vkGetDeviceImageSparseMemoryRequirements, 3) \
    X("vkCreateSamplerYcbcrConversionKHR", auto_vkCreateSamplerYcbcrConversion, 3) \
    X("vkDestroySamplerYcbcrConversionKHR", auto_vkDestroySamplerYcbcrConversion, 3) \
    X("vkGetDescriptorSetLayoutSupportKHR", auto_vkGetDescriptorSetLayoutSupport, 3) \
    X("vkCreateRenderPass2KHR", auto_vkCreateRenderPass2, 3) \
    X("vkCmdBeginRenderPass2KHR", auto_vkCmdBeginRenderPass2, 3) \
    X("vkCmdNextSubpass2KHR", auto_vkCmdNextSubpass2, 3) \
    X("vkCmdEndRenderPass2KHR", auto_vkCmdEndRenderPass2, 3) \
    X("vkGetSemaphoreCounterValueKHR", vkGetSemaphoreCounterValue, 3) \
    X("vkWaitSemaphoresKHR", vkWaitSemaphores, 3) \
    X("vkSignalSemaphoreKHR", vkSignalSemaphore, 3) \
    X("vkCmdDrawIndirectCountKHR", auto_vkCmdDrawIndirectCount, 3) \
    X("vkCmdDrawIndirectCountAMD", auto_vkCmdDrawIndirectCount, 3) \
    X("vkCmdDrawIndexedIndirectCountKHR", auto_vkCmdDrawIndexedIndirectCount, 3) \
    X("vkCmdDrawIndexedIndirectCountAMD", auto_vkCmdDrawIndexedIndirectCount, 3) \
    X("vkGetBufferOpaqueCaptureAddressKHR", auto_vkGetBufferOpaqueCaptureAddress, 3) \
    X("vkGetBufferDeviceAddressKHR", auto_vkGetBufferDeviceAddress, 3) \
    X("vkGetBufferDeviceAddressEXT", auto_vkGetBufferDeviceAddress, 3) \
    X("vkGetDeviceMemoryOpaqueCaptureAddressKHR", auto_vkGetDeviceMemoryOpaqueCaptureAddress, 3) \
    X("vkGetPhysicalDeviceToolPropertiesEXT", vkGetPhysicalDeviceToolProperties, 2) \
    X("vkCmdSetCullModeEXT", auto_vkCmdSetCullMode, 3) \
    X("vkCmdSetFrontFaceEXT", auto_vkCmdSetFrontFace, 3) \
    X("vkCmdSetPrimitiveTopologyEXT", auto_vkCmdSetPrimitiveTopology, 3) \
    X("vkCmdSetViewportWithCountEXT", auto_vkCmdSetViewportWithCount, 3) \
    X("vkCmdSetScissorWithCountEXT", auto_vkCmdSetScissorWithCount, 3) \
    X("vkCmdBindVertexBuffers2EXT", auto_vkCmdBindVertexBuffers2, 3) \
    X("vkCmdSetDepthTestEnableEXT", auto_vkCmdSetDepthTestEnable, 3) \
    X("vkCmdSetDepthWriteEnableEXT", auto_vkCmdSetDepthWriteEnable, 3) \
    X("vkCmdSetDepthCompareOpEXT", auto_vkCmdSetDepthCompareOp, 3) \
    X("vkCmdSetDepthBoundsTestEnableEXT", auto_vkCmdSetDepthBoundsTestEnable, 3) \
    X("vkCmdSetStencilTestEnableEXT", auto_vkCmdSetStencilTestEnable, 3) \
    X("vkCmdSetStencilOpEXT", auto_vkCmdSetStencilOp, 3) \
    X("vkCmdSetRasterizerDiscardEnableEXT", auto_vkCmdSetRasterizerDiscardEnable, 3) \
    X("vkCmdSetDepthBiasEnableEXT", auto_vkCmdSetDepthBiasEnable, 3) \
    X("vkCmdSetPrimitiveRestartEnableEXT", auto_vkCmdSetPrimitiveRestartEnable, 3) \
    X("vkCreatePrivateDataSlotEXT", auto_vkCreatePrivateDataSlot, 3) \
    X("vkDestroyPrivateDataSlotEXT", auto_vkDestroyPrivateDataSlot, 3) \
    X("vkSetPrivateDataEXT", auto_vkSetPrivateData, 3) \
    X("vkGetPrivateDataEXT", auto_vkGetPrivateData, 3) \
    X("vkCmdCopyBuffer2KHR", auto_vkCmdCopyBuffer2, 3) \
    X("vkCmdCopyImage2KHR", auto_vkCmdCopyImage2, 3) \
    X("vkCmdBlitImage2KHR", auto_vkCmdBlitImage2, 3) \
    X("vkCmdCopyBufferToImage2KHR", auto_vkCmdCopyBufferToImage2, 3) \
    X("vkCmdCopyImageToBuffer2KHR", auto_vkCmdCopyImageToBuffer2, 3) \
    X("vkCmdResolveImage2KHR", auto_vkCmdResolveImage2, 3) \
    X("vkCmdSetEvent2KHR", auto_vkCmdSetEvent2, 3) \
    X("vkCmdResetEvent2KHR", auto_vkCmdResetEvent2, 3) \
    X("vkCmdWaitEvents2KHR", auto_vkCmdWaitEvents2, 3) \
    X("vkCmdPipelineBarrier2KHR", auto_vkCmdPipelineBarrier2, 3) \
    X("vkQueueSubmit2KHR", vkQueueSubmit2, 3) \
    X("vkCmdWriteTimestamp2KHR", auto_vkCmdWriteTimestamp2, 3) \
    X("vkCmdBeginRenderingKHR", auto_vkCmdBeginRendering, 3) \
    X("vkCmdEndRenderingKHR", auto_vkCmdEndRendering, 3) \

#define KNOWN_EXTENSIONS \
    "VK_KHR_sampler_mirror_clamp_to_edge", \
    "VK_KHR_dynamic_rendering", \
    "VK_KHR_multiview", \
    "VK_KHR_get_physical_device_properties2", \
    "VK_KHR_device_group", \
    "VK_KHR_shader_draw_parameters", \
    "VK_EXT_texture_compression_astc_hdr", \
    "VK_KHR_maintenance1", \
    "VK_KHR_device_group_creation", \
    "VK_KHR_external_memory_capabilities", \
    "VK_KHR_external_memory", \
    "VK_KHR_external_semaphore_capabilities", \
    "VK_KHR_external_semaphore", \
    "VK_KHR_shader_float16_int8", \
    "VK_KHR_16bit_storage", \
    "VK_KHR_descriptor_update_template", \
    "VK_KHR_imageless_framebuffer", \
    "VK_KHR_create_renderpass2", \
    "VK_KHR_external_fence_capabilities", \
    "VK_KHR_external_fence", \
    "VK_KHR_maintenance2", \
    "VK_KHR_variable_pointers", \
    "VK_KHR_dedicated_allocation", \
    "VK_EXT_sampler_filter_minmax", \
    "VK_KHR_storage_buffer_storage_class", \
    "VK_EXT_inline_uniform_block", \
    "VK_KHR_relaxed_block_layout", \
    "VK_KHR_get_memory_requirements2", \
    "VK_KHR_image_format_list", \
    "VK_KHR_sampler_ycbcr_conversion", \
    "VK_KHR_bind_memory2", \
    "VK_EXT_descriptor_indexing", \
    "VK_EXT_shader_viewport_index_layer", \
    "VK_KHR_maintenance3", \
    "VK_KHR_draw_indirect_count", \
    "VK_KHR_shader_subgroup_extended_types", \
    "VK_KHR_8bit_storage", \
    "VK_KHR_shader_atomic_int64", \
    "VK_EXT_pipeline_creation_feedback", \
    "VK_KHR_driver_properties", \
    "VK_KHR_shader_float_controls", \
    "VK_KHR_depth_stencil_resolve", \
    "VK_KHR_timeline_semaphore", \
    "VK_KHR_vulkan_memory_model", \
    "VK_KHR_shader_terminate_invocation", \
    "VK_EXT_scalar_block_layout", \
    "VK_EXT_subgroup_size_control", \
    "VK_KHR_spirv_1_4", \
    "VK_KHR_separate_depth_stencil_layouts", \
    "VK_EXT_tooling_info", \
    "VK_EXT_separate_stencil_usage", \
    "VK_KHR_uniform_buffer_standard_layout", \
    "VK_KHR_buffer_device_address", \
    "VK_EXT_host_query_reset", \
    "VK_EXT_extended_dynamic_state", \
    "VK_EXT_shader_demote_to_helper_invocation", \
    "VK_KHR_shader_integer_dot_product", \
    "VK_EXT_texel_buffer_alignment", \
    "VK_KHR_shader_non_semantic_info", \
    "VK_EXT_private_data", \
    "VK_EXT_pipeline_creation_cache_control", \
    "VK_KHR_synchronization2", \
    "VK_KHR_zero_initialize_workgroup_memory", \
    "VK_EXT_ycbcr_2plane_444_formats", \
    "VK_EXT_image_robustness", \
    "VK_KHR_copy_commands2", \
    "VK_EXT_4444_formats", \
    "VK_KHR_format_feature_flags2", \
    "VK_EXT_extended_dynamic_state2", \
    "VK_KHR_maintenance4", \
    "VK_EXT_robustness2", \
    "VK_KHR_robustness2", \
    "VK_EXT_vertex_attribute_divisor", \
    "VK_KHR_vertex_attribute_divisor", \
    "VK_EXT_index_type_uint8", \
    "VK_KHR_index_type_uint8", \
    "VK_EXT_extended_dynamic_state3", \
    "VK_EXT_line_rasterization", \
    "VK_KHR_line_rasterization", \
    "VK_KHR_portability_subset", \
    "VK_EXT_memory_budget", \
    "VK_EXT_shader_stencil_export", \
    "VK_EXT_fragment_shader_interlock", \
    "VK_EXT_shader_viewport_index_layer", \
    "VK_EXT_post_depth_coverage", \
    "VK_KHR_fragment_shader_barycentric", \
    "VK_EXT_shader_atomic_float", \
    "VK_EXT_depth_clip_control", \
    "VK_EXT_image_2d_view_of_3d", \
    "VK_EXT_load_store_op_none", \
    "VK_KHR_load_store_op_none", \
    "VK_EXT_sample_locations", \
    "VK_KHR_shader_subgroup_uniform_control_flow", \
    "VK_KHR_shader_maximal_reconvergence", \
    "VK_KHR_shader_subgroup_rotate", \
    "VK_KHR_shader_expect_assume", \
    "VK_KHR_shader_float_controls2", \
    "VK_KHR_shader_relaxed_extended_instruction", \
