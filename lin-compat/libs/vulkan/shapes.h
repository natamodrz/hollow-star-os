/* Written by tools/vulkan-tables.py from vk.xml of Khronos. Do not change it here.
 * Copyright 2015-2026 The Khronos Group Inc. SPDX-License-Identifier: Apache-2.0 OR MIT */

/* What the numbers mean is in pack.h. */
#ifndef DELTA_SHAPES_H
#define DELTA_SHAPES_H
#define PACK_SUM 0x86069018ll
struct args_vkCreateInstance { const VkInstanceCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkInstance* pInstance; };
typedef struct args_vkCreateInstance args_vkCreateInstance;
struct args_vkDestroyInstance { VkInstance instance; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyInstance args_vkDestroyInstance;
struct args_vkEnumeratePhysicalDevices { VkInstance instance; uint32_t* pPhysicalDeviceCount; VkPhysicalDevice* pPhysicalDevices; };
typedef struct args_vkEnumeratePhysicalDevices args_vkEnumeratePhysicalDevices;
struct args_vkGetPhysicalDeviceFeatures { VkPhysicalDevice physicalDevice; VkPhysicalDeviceFeatures* pFeatures; };
typedef struct args_vkGetPhysicalDeviceFeatures args_vkGetPhysicalDeviceFeatures;
struct args_vkGetPhysicalDeviceFormatProperties { VkPhysicalDevice physicalDevice; VkFormat format; VkFormatProperties* pFormatProperties; };
typedef struct args_vkGetPhysicalDeviceFormatProperties args_vkGetPhysicalDeviceFormatProperties;
struct args_vkGetPhysicalDeviceImageFormatProperties { VkPhysicalDevice physicalDevice; VkFormat format; VkImageType type; VkImageTiling tiling; VkImageUsageFlags usage; VkImageCreateFlags flags; VkImageFormatProperties* pImageFormatProperties; };
typedef struct args_vkGetPhysicalDeviceImageFormatProperties args_vkGetPhysicalDeviceImageFormatProperties;
struct args_vkGetPhysicalDeviceProperties { VkPhysicalDevice physicalDevice; VkPhysicalDeviceProperties* pProperties; };
typedef struct args_vkGetPhysicalDeviceProperties args_vkGetPhysicalDeviceProperties;
struct args_vkGetPhysicalDeviceQueueFamilyProperties { VkPhysicalDevice physicalDevice; uint32_t* pQueueFamilyPropertyCount; VkQueueFamilyProperties* pQueueFamilyProperties; };
typedef struct args_vkGetPhysicalDeviceQueueFamilyProperties args_vkGetPhysicalDeviceQueueFamilyProperties;
struct args_vkGetPhysicalDeviceMemoryProperties { VkPhysicalDevice physicalDevice; VkPhysicalDeviceMemoryProperties* pMemoryProperties; };
typedef struct args_vkGetPhysicalDeviceMemoryProperties args_vkGetPhysicalDeviceMemoryProperties;
struct args_vkGetInstanceProcAddr { VkInstance instance; const char* pName; };
typedef struct args_vkGetInstanceProcAddr args_vkGetInstanceProcAddr;
struct args_vkGetDeviceProcAddr { VkDevice device; const char* pName; };
typedef struct args_vkGetDeviceProcAddr args_vkGetDeviceProcAddr;
struct args_vkCreateDevice { VkPhysicalDevice physicalDevice; const VkDeviceCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkDevice* pDevice; };
typedef struct args_vkCreateDevice args_vkCreateDevice;
struct args_vkDestroyDevice { VkDevice device; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyDevice args_vkDestroyDevice;
struct args_vkEnumerateInstanceExtensionProperties { const char* pLayerName; uint32_t* pPropertyCount; VkExtensionProperties* pProperties; };
typedef struct args_vkEnumerateInstanceExtensionProperties args_vkEnumerateInstanceExtensionProperties;
struct args_vkEnumerateDeviceExtensionProperties { VkPhysicalDevice physicalDevice; const char* pLayerName; uint32_t* pPropertyCount; VkExtensionProperties* pProperties; };
typedef struct args_vkEnumerateDeviceExtensionProperties args_vkEnumerateDeviceExtensionProperties;
struct args_vkEnumerateInstanceLayerProperties { uint32_t* pPropertyCount; VkLayerProperties* pProperties; };
typedef struct args_vkEnumerateInstanceLayerProperties args_vkEnumerateInstanceLayerProperties;
struct args_vkEnumerateDeviceLayerProperties { VkPhysicalDevice physicalDevice; uint32_t* pPropertyCount; VkLayerProperties* pProperties; };
typedef struct args_vkEnumerateDeviceLayerProperties args_vkEnumerateDeviceLayerProperties;
struct args_vkGetDeviceQueue { VkDevice device; uint32_t queueFamilyIndex; uint32_t queueIndex; VkQueue* pQueue; };
typedef struct args_vkGetDeviceQueue args_vkGetDeviceQueue;
struct args_vkQueueSubmit { VkQueue queue; uint32_t submitCount; const VkSubmitInfo* pSubmits; VkFence fence; };
typedef struct args_vkQueueSubmit args_vkQueueSubmit;
struct args_vkQueueWaitIdle { VkQueue queue; };
typedef struct args_vkQueueWaitIdle args_vkQueueWaitIdle;
struct args_vkDeviceWaitIdle { VkDevice device; };
typedef struct args_vkDeviceWaitIdle args_vkDeviceWaitIdle;
struct args_vkAllocateMemory { VkDevice device; const VkMemoryAllocateInfo* pAllocateInfo; const VkAllocationCallbacks* pAllocator; VkDeviceMemory* pMemory; };
typedef struct args_vkAllocateMemory args_vkAllocateMemory;
struct args_vkFreeMemory { VkDevice device; VkDeviceMemory memory; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkFreeMemory args_vkFreeMemory;
struct args_vkMapMemory { VkDevice device; VkDeviceMemory memory; VkDeviceSize offset; VkDeviceSize size; VkMemoryMapFlags flags; void** ppData; };
typedef struct args_vkMapMemory args_vkMapMemory;
struct args_vkUnmapMemory { VkDevice device; VkDeviceMemory memory; };
typedef struct args_vkUnmapMemory args_vkUnmapMemory;
struct args_vkFlushMappedMemoryRanges { VkDevice device; uint32_t memoryRangeCount; const VkMappedMemoryRange* pMemoryRanges; };
typedef struct args_vkFlushMappedMemoryRanges args_vkFlushMappedMemoryRanges;
struct args_vkInvalidateMappedMemoryRanges { VkDevice device; uint32_t memoryRangeCount; const VkMappedMemoryRange* pMemoryRanges; };
typedef struct args_vkInvalidateMappedMemoryRanges args_vkInvalidateMappedMemoryRanges;
struct args_vkGetDeviceMemoryCommitment { VkDevice device; VkDeviceMemory memory; VkDeviceSize* pCommittedMemoryInBytes; };
typedef struct args_vkGetDeviceMemoryCommitment args_vkGetDeviceMemoryCommitment;
struct args_vkBindBufferMemory { VkDevice device; VkBuffer buffer; VkDeviceMemory memory; VkDeviceSize memoryOffset; };
typedef struct args_vkBindBufferMemory args_vkBindBufferMemory;
struct args_vkBindImageMemory { VkDevice device; VkImage image; VkDeviceMemory memory; VkDeviceSize memoryOffset; };
typedef struct args_vkBindImageMemory args_vkBindImageMemory;
struct args_vkGetBufferMemoryRequirements { VkDevice device; VkBuffer buffer; VkMemoryRequirements* pMemoryRequirements; };
typedef struct args_vkGetBufferMemoryRequirements args_vkGetBufferMemoryRequirements;
struct args_vkGetImageMemoryRequirements { VkDevice device; VkImage image; VkMemoryRequirements* pMemoryRequirements; };
typedef struct args_vkGetImageMemoryRequirements args_vkGetImageMemoryRequirements;
struct args_vkGetImageSparseMemoryRequirements { VkDevice device; VkImage image; uint32_t* pSparseMemoryRequirementCount; VkSparseImageMemoryRequirements* pSparseMemoryRequirements; };
typedef struct args_vkGetImageSparseMemoryRequirements args_vkGetImageSparseMemoryRequirements;
struct args_vkGetPhysicalDeviceSparseImageFormatProperties { VkPhysicalDevice physicalDevice; VkFormat format; VkImageType type; VkSampleCountFlagBits samples; VkImageUsageFlags usage; VkImageTiling tiling; uint32_t* pPropertyCount; VkSparseImageFormatProperties* pProperties; };
typedef struct args_vkGetPhysicalDeviceSparseImageFormatProperties args_vkGetPhysicalDeviceSparseImageFormatProperties;
struct args_vkQueueBindSparse { VkQueue queue; uint32_t bindInfoCount; const VkBindSparseInfo* pBindInfo; VkFence fence; };
typedef struct args_vkQueueBindSparse args_vkQueueBindSparse;
struct args_vkCreateFence { VkDevice device; const VkFenceCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkFence* pFence; };
typedef struct args_vkCreateFence args_vkCreateFence;
struct args_vkDestroyFence { VkDevice device; VkFence fence; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyFence args_vkDestroyFence;
struct args_vkResetFences { VkDevice device; uint32_t fenceCount; const VkFence* pFences; };
typedef struct args_vkResetFences args_vkResetFences;
struct args_vkGetFenceStatus { VkDevice device; VkFence fence; };
typedef struct args_vkGetFenceStatus args_vkGetFenceStatus;
struct args_vkWaitForFences { VkDevice device; uint32_t fenceCount; const VkFence* pFences; VkBool32 waitAll; uint64_t timeout; };
typedef struct args_vkWaitForFences args_vkWaitForFences;
struct args_vkCreateSemaphore { VkDevice device; const VkSemaphoreCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkSemaphore* pSemaphore; };
typedef struct args_vkCreateSemaphore args_vkCreateSemaphore;
struct args_vkDestroySemaphore { VkDevice device; VkSemaphore semaphore; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroySemaphore args_vkDestroySemaphore;
struct args_vkCreateQueryPool { VkDevice device; const VkQueryPoolCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkQueryPool* pQueryPool; };
typedef struct args_vkCreateQueryPool args_vkCreateQueryPool;
struct args_vkDestroyQueryPool { VkDevice device; VkQueryPool queryPool; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyQueryPool args_vkDestroyQueryPool;
struct args_vkGetQueryPoolResults { VkDevice device; VkQueryPool queryPool; uint32_t firstQuery; uint32_t queryCount; size_t dataSize; void* pData; VkDeviceSize stride; VkQueryResultFlags flags; };
typedef struct args_vkGetQueryPoolResults args_vkGetQueryPoolResults;
struct args_vkCreateBuffer { VkDevice device; const VkBufferCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkBuffer* pBuffer; };
typedef struct args_vkCreateBuffer args_vkCreateBuffer;
struct args_vkDestroyBuffer { VkDevice device; VkBuffer buffer; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyBuffer args_vkDestroyBuffer;
struct args_vkCreateImage { VkDevice device; const VkImageCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkImage* pImage; };
typedef struct args_vkCreateImage args_vkCreateImage;
struct args_vkDestroyImage { VkDevice device; VkImage image; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyImage args_vkDestroyImage;
struct args_vkGetImageSubresourceLayout { VkDevice device; VkImage image; const VkImageSubresource* pSubresource; VkSubresourceLayout* pLayout; };
typedef struct args_vkGetImageSubresourceLayout args_vkGetImageSubresourceLayout;
struct args_vkCreateImageView { VkDevice device; const VkImageViewCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkImageView* pView; };
typedef struct args_vkCreateImageView args_vkCreateImageView;
struct args_vkDestroyImageView { VkDevice device; VkImageView imageView; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyImageView args_vkDestroyImageView;
struct args_vkCreateCommandPool { VkDevice device; const VkCommandPoolCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkCommandPool* pCommandPool; };
typedef struct args_vkCreateCommandPool args_vkCreateCommandPool;
struct args_vkDestroyCommandPool { VkDevice device; VkCommandPool commandPool; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyCommandPool args_vkDestroyCommandPool;
struct args_vkResetCommandPool { VkDevice device; VkCommandPool commandPool; VkCommandPoolResetFlags flags; };
typedef struct args_vkResetCommandPool args_vkResetCommandPool;
struct args_vkAllocateCommandBuffers { VkDevice device; const VkCommandBufferAllocateInfo* pAllocateInfo; VkCommandBuffer* pCommandBuffers; };
typedef struct args_vkAllocateCommandBuffers args_vkAllocateCommandBuffers;
struct args_vkFreeCommandBuffers { VkDevice device; VkCommandPool commandPool; uint32_t commandBufferCount; const VkCommandBuffer* pCommandBuffers; };
typedef struct args_vkFreeCommandBuffers args_vkFreeCommandBuffers;
struct args_vkBeginCommandBuffer { VkCommandBuffer commandBuffer; const VkCommandBufferBeginInfo* pBeginInfo; };
typedef struct args_vkBeginCommandBuffer args_vkBeginCommandBuffer;
struct args_vkEndCommandBuffer { VkCommandBuffer commandBuffer; };
typedef struct args_vkEndCommandBuffer args_vkEndCommandBuffer;
struct args_vkResetCommandBuffer { VkCommandBuffer commandBuffer; VkCommandBufferResetFlags flags; };
typedef struct args_vkResetCommandBuffer args_vkResetCommandBuffer;
struct args_vkCmdCopyBuffer { VkCommandBuffer commandBuffer; VkBuffer srcBuffer; VkBuffer dstBuffer; uint32_t regionCount; const VkBufferCopy* pRegions; };
typedef struct args_vkCmdCopyBuffer args_vkCmdCopyBuffer;
struct args_vkCmdCopyImage { VkCommandBuffer commandBuffer; VkImage srcImage; VkImageLayout srcImageLayout; VkImage dstImage; VkImageLayout dstImageLayout; uint32_t regionCount; const VkImageCopy* pRegions; };
typedef struct args_vkCmdCopyImage args_vkCmdCopyImage;
struct args_vkCmdCopyBufferToImage { VkCommandBuffer commandBuffer; VkBuffer srcBuffer; VkImage dstImage; VkImageLayout dstImageLayout; uint32_t regionCount; const VkBufferImageCopy* pRegions; };
typedef struct args_vkCmdCopyBufferToImage args_vkCmdCopyBufferToImage;
struct args_vkCmdCopyImageToBuffer { VkCommandBuffer commandBuffer; VkImage srcImage; VkImageLayout srcImageLayout; VkBuffer dstBuffer; uint32_t regionCount; const VkBufferImageCopy* pRegions; };
typedef struct args_vkCmdCopyImageToBuffer args_vkCmdCopyImageToBuffer;
struct args_vkCmdUpdateBuffer { VkCommandBuffer commandBuffer; VkBuffer dstBuffer; VkDeviceSize dstOffset; VkDeviceSize dataSize; const void* pData; };
typedef struct args_vkCmdUpdateBuffer args_vkCmdUpdateBuffer;
struct args_vkCmdFillBuffer { VkCommandBuffer commandBuffer; VkBuffer dstBuffer; VkDeviceSize dstOffset; VkDeviceSize size; uint32_t data; };
typedef struct args_vkCmdFillBuffer args_vkCmdFillBuffer;
struct args_vkCmdPipelineBarrier { VkCommandBuffer commandBuffer; VkPipelineStageFlags srcStageMask; VkPipelineStageFlags dstStageMask; VkDependencyFlags dependencyFlags; uint32_t memoryBarrierCount; const VkMemoryBarrier* pMemoryBarriers; uint32_t bufferMemoryBarrierCount; const VkBufferMemoryBarrier* pBufferMemoryBarriers; uint32_t imageMemoryBarrierCount; const VkImageMemoryBarrier* pImageMemoryBarriers; };
typedef struct args_vkCmdPipelineBarrier args_vkCmdPipelineBarrier;
struct args_vkCmdBeginQuery { VkCommandBuffer commandBuffer; VkQueryPool queryPool; uint32_t query; VkQueryControlFlags flags; };
typedef struct args_vkCmdBeginQuery args_vkCmdBeginQuery;
struct args_vkCmdEndQuery { VkCommandBuffer commandBuffer; VkQueryPool queryPool; uint32_t query; };
typedef struct args_vkCmdEndQuery args_vkCmdEndQuery;
struct args_vkCmdResetQueryPool { VkCommandBuffer commandBuffer; VkQueryPool queryPool; uint32_t firstQuery; uint32_t queryCount; };
typedef struct args_vkCmdResetQueryPool args_vkCmdResetQueryPool;
struct args_vkCmdWriteTimestamp { VkCommandBuffer commandBuffer; VkPipelineStageFlagBits pipelineStage; VkQueryPool queryPool; uint32_t query; };
typedef struct args_vkCmdWriteTimestamp args_vkCmdWriteTimestamp;
struct args_vkCmdCopyQueryPoolResults { VkCommandBuffer commandBuffer; VkQueryPool queryPool; uint32_t firstQuery; uint32_t queryCount; VkBuffer dstBuffer; VkDeviceSize dstOffset; VkDeviceSize stride; VkQueryResultFlags flags; };
typedef struct args_vkCmdCopyQueryPoolResults args_vkCmdCopyQueryPoolResults;
struct args_vkCmdExecuteCommands { VkCommandBuffer commandBuffer; uint32_t commandBufferCount; const VkCommandBuffer* pCommandBuffers; };
typedef struct args_vkCmdExecuteCommands args_vkCmdExecuteCommands;
struct args_vkCreateEvent { VkDevice device; const VkEventCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkEvent* pEvent; };
typedef struct args_vkCreateEvent args_vkCreateEvent;
struct args_vkDestroyEvent { VkDevice device; VkEvent event; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyEvent args_vkDestroyEvent;
struct args_vkGetEventStatus { VkDevice device; VkEvent event; };
typedef struct args_vkGetEventStatus args_vkGetEventStatus;
struct args_vkSetEvent { VkDevice device; VkEvent event; };
typedef struct args_vkSetEvent args_vkSetEvent;
struct args_vkResetEvent { VkDevice device; VkEvent event; };
typedef struct args_vkResetEvent args_vkResetEvent;
struct args_vkCreateBufferView { VkDevice device; const VkBufferViewCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkBufferView* pView; };
typedef struct args_vkCreateBufferView args_vkCreateBufferView;
struct args_vkDestroyBufferView { VkDevice device; VkBufferView bufferView; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyBufferView args_vkDestroyBufferView;
struct args_vkCreateShaderModule { VkDevice device; const VkShaderModuleCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkShaderModule* pShaderModule; };
typedef struct args_vkCreateShaderModule args_vkCreateShaderModule;
struct args_vkDestroyShaderModule { VkDevice device; VkShaderModule shaderModule; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyShaderModule args_vkDestroyShaderModule;
struct args_vkCreatePipelineCache { VkDevice device; const VkPipelineCacheCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkPipelineCache* pPipelineCache; };
typedef struct args_vkCreatePipelineCache args_vkCreatePipelineCache;
struct args_vkDestroyPipelineCache { VkDevice device; VkPipelineCache pipelineCache; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyPipelineCache args_vkDestroyPipelineCache;
struct args_vkGetPipelineCacheData { VkDevice device; VkPipelineCache pipelineCache; size_t* pDataSize; void* pData; };
typedef struct args_vkGetPipelineCacheData args_vkGetPipelineCacheData;
struct args_vkMergePipelineCaches { VkDevice device; VkPipelineCache dstCache; uint32_t srcCacheCount; const VkPipelineCache* pSrcCaches; };
typedef struct args_vkMergePipelineCaches args_vkMergePipelineCaches;
struct args_vkCreateComputePipelines { VkDevice device; VkPipelineCache pipelineCache; uint32_t createInfoCount; const VkComputePipelineCreateInfo* pCreateInfos; const VkAllocationCallbacks* pAllocator; VkPipeline* pPipelines; };
typedef struct args_vkCreateComputePipelines args_vkCreateComputePipelines;
struct args_vkDestroyPipeline { VkDevice device; VkPipeline pipeline; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyPipeline args_vkDestroyPipeline;
struct args_vkCreatePipelineLayout { VkDevice device; const VkPipelineLayoutCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkPipelineLayout* pPipelineLayout; };
typedef struct args_vkCreatePipelineLayout args_vkCreatePipelineLayout;
struct args_vkDestroyPipelineLayout { VkDevice device; VkPipelineLayout pipelineLayout; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyPipelineLayout args_vkDestroyPipelineLayout;
struct args_vkCreateSampler { VkDevice device; const VkSamplerCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkSampler* pSampler; };
typedef struct args_vkCreateSampler args_vkCreateSampler;
struct args_vkDestroySampler { VkDevice device; VkSampler sampler; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroySampler args_vkDestroySampler;
struct args_vkCreateDescriptorSetLayout { VkDevice device; const VkDescriptorSetLayoutCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkDescriptorSetLayout* pSetLayout; };
typedef struct args_vkCreateDescriptorSetLayout args_vkCreateDescriptorSetLayout;
struct args_vkDestroyDescriptorSetLayout { VkDevice device; VkDescriptorSetLayout descriptorSetLayout; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyDescriptorSetLayout args_vkDestroyDescriptorSetLayout;
struct args_vkCreateDescriptorPool { VkDevice device; const VkDescriptorPoolCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkDescriptorPool* pDescriptorPool; };
typedef struct args_vkCreateDescriptorPool args_vkCreateDescriptorPool;
struct args_vkDestroyDescriptorPool { VkDevice device; VkDescriptorPool descriptorPool; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyDescriptorPool args_vkDestroyDescriptorPool;
struct args_vkResetDescriptorPool { VkDevice device; VkDescriptorPool descriptorPool; VkDescriptorPoolResetFlags flags; };
typedef struct args_vkResetDescriptorPool args_vkResetDescriptorPool;
struct args_vkAllocateDescriptorSets { VkDevice device; const VkDescriptorSetAllocateInfo* pAllocateInfo; VkDescriptorSet* pDescriptorSets; };
typedef struct args_vkAllocateDescriptorSets args_vkAllocateDescriptorSets;
struct args_vkFreeDescriptorSets { VkDevice device; VkDescriptorPool descriptorPool; uint32_t descriptorSetCount; const VkDescriptorSet* pDescriptorSets; };
typedef struct args_vkFreeDescriptorSets args_vkFreeDescriptorSets;
struct args_vkUpdateDescriptorSets { VkDevice device; uint32_t descriptorWriteCount; const VkWriteDescriptorSet* pDescriptorWrites; uint32_t descriptorCopyCount; const VkCopyDescriptorSet* pDescriptorCopies; };
typedef struct args_vkUpdateDescriptorSets args_vkUpdateDescriptorSets;
struct args_vkCmdBindPipeline { VkCommandBuffer commandBuffer; VkPipelineBindPoint pipelineBindPoint; VkPipeline pipeline; };
typedef struct args_vkCmdBindPipeline args_vkCmdBindPipeline;
struct args_vkCmdBindDescriptorSets { VkCommandBuffer commandBuffer; VkPipelineBindPoint pipelineBindPoint; VkPipelineLayout layout; uint32_t firstSet; uint32_t descriptorSetCount; const VkDescriptorSet* pDescriptorSets; uint32_t dynamicOffsetCount; const uint32_t* pDynamicOffsets; };
typedef struct args_vkCmdBindDescriptorSets args_vkCmdBindDescriptorSets;
struct args_vkCmdClearColorImage { VkCommandBuffer commandBuffer; VkImage image; VkImageLayout imageLayout; const VkClearColorValue* pColor; uint32_t rangeCount; const VkImageSubresourceRange* pRanges; };
typedef struct args_vkCmdClearColorImage args_vkCmdClearColorImage;
struct args_vkCmdDispatch { VkCommandBuffer commandBuffer; uint32_t groupCountX; uint32_t groupCountY; uint32_t groupCountZ; };
typedef struct args_vkCmdDispatch args_vkCmdDispatch;
struct args_vkCmdDispatchIndirect { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; };
typedef struct args_vkCmdDispatchIndirect args_vkCmdDispatchIndirect;
struct args_vkCmdSetEvent { VkCommandBuffer commandBuffer; VkEvent event; VkPipelineStageFlags stageMask; };
typedef struct args_vkCmdSetEvent args_vkCmdSetEvent;
struct args_vkCmdResetEvent { VkCommandBuffer commandBuffer; VkEvent event; VkPipelineStageFlags stageMask; };
typedef struct args_vkCmdResetEvent args_vkCmdResetEvent;
struct args_vkCmdWaitEvents { VkCommandBuffer commandBuffer; uint32_t eventCount; const VkEvent* pEvents; VkPipelineStageFlags srcStageMask; VkPipelineStageFlags dstStageMask; uint32_t memoryBarrierCount; const VkMemoryBarrier* pMemoryBarriers; uint32_t bufferMemoryBarrierCount; const VkBufferMemoryBarrier* pBufferMemoryBarriers; uint32_t imageMemoryBarrierCount; const VkImageMemoryBarrier* pImageMemoryBarriers; };
typedef struct args_vkCmdWaitEvents args_vkCmdWaitEvents;
struct args_vkCmdPushConstants { VkCommandBuffer commandBuffer; VkPipelineLayout layout; VkShaderStageFlags stageFlags; uint32_t offset; uint32_t size; const void* pValues; };
typedef struct args_vkCmdPushConstants args_vkCmdPushConstants;
struct args_vkCreateGraphicsPipelines { VkDevice device; VkPipelineCache pipelineCache; uint32_t createInfoCount; const VkGraphicsPipelineCreateInfo* pCreateInfos; const VkAllocationCallbacks* pAllocator; VkPipeline* pPipelines; };
typedef struct args_vkCreateGraphicsPipelines args_vkCreateGraphicsPipelines;
struct args_vkCreateFramebuffer { VkDevice device; const VkFramebufferCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkFramebuffer* pFramebuffer; };
typedef struct args_vkCreateFramebuffer args_vkCreateFramebuffer;
struct args_vkDestroyFramebuffer { VkDevice device; VkFramebuffer framebuffer; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyFramebuffer args_vkDestroyFramebuffer;
struct args_vkCreateRenderPass { VkDevice device; const VkRenderPassCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkRenderPass* pRenderPass; };
typedef struct args_vkCreateRenderPass args_vkCreateRenderPass;
struct args_vkDestroyRenderPass { VkDevice device; VkRenderPass renderPass; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyRenderPass args_vkDestroyRenderPass;
struct args_vkGetRenderAreaGranularity { VkDevice device; VkRenderPass renderPass; VkExtent2D* pGranularity; };
typedef struct args_vkGetRenderAreaGranularity args_vkGetRenderAreaGranularity;
struct args_vkCmdSetViewport { VkCommandBuffer commandBuffer; uint32_t firstViewport; uint32_t viewportCount; const VkViewport* pViewports; };
typedef struct args_vkCmdSetViewport args_vkCmdSetViewport;
struct args_vkCmdSetScissor { VkCommandBuffer commandBuffer; uint32_t firstScissor; uint32_t scissorCount; const VkRect2D* pScissors; };
typedef struct args_vkCmdSetScissor args_vkCmdSetScissor;
struct args_vkCmdSetLineWidth { VkCommandBuffer commandBuffer; float lineWidth; };
typedef struct args_vkCmdSetLineWidth args_vkCmdSetLineWidth;
struct args_vkCmdSetDepthBias { VkCommandBuffer commandBuffer; float depthBiasConstantFactor; float depthBiasClamp; float depthBiasSlopeFactor; };
typedef struct args_vkCmdSetDepthBias args_vkCmdSetDepthBias;
struct args_vkCmdSetBlendConstants { VkCommandBuffer commandBuffer; const float *blendConstants; };
typedef struct args_vkCmdSetBlendConstants args_vkCmdSetBlendConstants;
struct args_vkCmdSetDepthBounds { VkCommandBuffer commandBuffer; float minDepthBounds; float maxDepthBounds; };
typedef struct args_vkCmdSetDepthBounds args_vkCmdSetDepthBounds;
struct args_vkCmdSetStencilCompareMask { VkCommandBuffer commandBuffer; VkStencilFaceFlags faceMask; uint32_t compareMask; };
typedef struct args_vkCmdSetStencilCompareMask args_vkCmdSetStencilCompareMask;
struct args_vkCmdSetStencilWriteMask { VkCommandBuffer commandBuffer; VkStencilFaceFlags faceMask; uint32_t writeMask; };
typedef struct args_vkCmdSetStencilWriteMask args_vkCmdSetStencilWriteMask;
struct args_vkCmdSetStencilReference { VkCommandBuffer commandBuffer; VkStencilFaceFlags faceMask; uint32_t reference; };
typedef struct args_vkCmdSetStencilReference args_vkCmdSetStencilReference;
struct args_vkCmdBindIndexBuffer { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; VkIndexType indexType; };
typedef struct args_vkCmdBindIndexBuffer args_vkCmdBindIndexBuffer;
struct args_vkCmdBindVertexBuffers { VkCommandBuffer commandBuffer; uint32_t firstBinding; uint32_t bindingCount; const VkBuffer* pBuffers; const VkDeviceSize* pOffsets; };
typedef struct args_vkCmdBindVertexBuffers args_vkCmdBindVertexBuffers;
struct args_vkCmdDraw { VkCommandBuffer commandBuffer; uint32_t vertexCount; uint32_t instanceCount; uint32_t firstVertex; uint32_t firstInstance; };
typedef struct args_vkCmdDraw args_vkCmdDraw;
struct args_vkCmdDrawIndexed { VkCommandBuffer commandBuffer; uint32_t indexCount; uint32_t instanceCount; uint32_t firstIndex; int32_t vertexOffset; uint32_t firstInstance; };
typedef struct args_vkCmdDrawIndexed args_vkCmdDrawIndexed;
struct args_vkCmdDrawIndirect { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; uint32_t drawCount; uint32_t stride; };
typedef struct args_vkCmdDrawIndirect args_vkCmdDrawIndirect;
struct args_vkCmdDrawIndexedIndirect { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; uint32_t drawCount; uint32_t stride; };
typedef struct args_vkCmdDrawIndexedIndirect args_vkCmdDrawIndexedIndirect;
struct args_vkCmdBlitImage { VkCommandBuffer commandBuffer; VkImage srcImage; VkImageLayout srcImageLayout; VkImage dstImage; VkImageLayout dstImageLayout; uint32_t regionCount; const VkImageBlit* pRegions; VkFilter filter; };
typedef struct args_vkCmdBlitImage args_vkCmdBlitImage;
struct args_vkCmdClearDepthStencilImage { VkCommandBuffer commandBuffer; VkImage image; VkImageLayout imageLayout; const VkClearDepthStencilValue* pDepthStencil; uint32_t rangeCount; const VkImageSubresourceRange* pRanges; };
typedef struct args_vkCmdClearDepthStencilImage args_vkCmdClearDepthStencilImage;
struct args_vkCmdClearAttachments { VkCommandBuffer commandBuffer; uint32_t attachmentCount; const VkClearAttachment* pAttachments; uint32_t rectCount; const VkClearRect* pRects; };
typedef struct args_vkCmdClearAttachments args_vkCmdClearAttachments;
struct args_vkCmdResolveImage { VkCommandBuffer commandBuffer; VkImage srcImage; VkImageLayout srcImageLayout; VkImage dstImage; VkImageLayout dstImageLayout; uint32_t regionCount; const VkImageResolve* pRegions; };
typedef struct args_vkCmdResolveImage args_vkCmdResolveImage;
struct args_vkCmdBeginRenderPass { VkCommandBuffer commandBuffer; const VkRenderPassBeginInfo* pRenderPassBegin; VkSubpassContents contents; };
typedef struct args_vkCmdBeginRenderPass args_vkCmdBeginRenderPass;
struct args_vkCmdNextSubpass { VkCommandBuffer commandBuffer; VkSubpassContents contents; };
typedef struct args_vkCmdNextSubpass args_vkCmdNextSubpass;
struct args_vkCmdEndRenderPass { VkCommandBuffer commandBuffer; };
typedef struct args_vkCmdEndRenderPass args_vkCmdEndRenderPass;
struct args_vkEnumerateInstanceVersion { uint32_t* pApiVersion; };
typedef struct args_vkEnumerateInstanceVersion args_vkEnumerateInstanceVersion;
struct args_vkBindBufferMemory2 { VkDevice device; uint32_t bindInfoCount; const VkBindBufferMemoryInfo* pBindInfos; };
typedef struct args_vkBindBufferMemory2 args_vkBindBufferMemory2;
struct args_vkBindImageMemory2 { VkDevice device; uint32_t bindInfoCount; const VkBindImageMemoryInfo* pBindInfos; };
typedef struct args_vkBindImageMemory2 args_vkBindImageMemory2;
struct args_vkGetDeviceGroupPeerMemoryFeatures { VkDevice device; uint32_t heapIndex; uint32_t localDeviceIndex; uint32_t remoteDeviceIndex; VkPeerMemoryFeatureFlags* pPeerMemoryFeatures; };
typedef struct args_vkGetDeviceGroupPeerMemoryFeatures args_vkGetDeviceGroupPeerMemoryFeatures;
struct args_vkCmdSetDeviceMask { VkCommandBuffer commandBuffer; uint32_t deviceMask; };
typedef struct args_vkCmdSetDeviceMask args_vkCmdSetDeviceMask;
struct args_vkEnumeratePhysicalDeviceGroups { VkInstance instance; uint32_t* pPhysicalDeviceGroupCount; VkPhysicalDeviceGroupProperties* pPhysicalDeviceGroupProperties; };
typedef struct args_vkEnumeratePhysicalDeviceGroups args_vkEnumeratePhysicalDeviceGroups;
struct args_vkGetImageMemoryRequirements2 { VkDevice device; const VkImageMemoryRequirementsInfo2* pInfo; VkMemoryRequirements2* pMemoryRequirements; };
typedef struct args_vkGetImageMemoryRequirements2 args_vkGetImageMemoryRequirements2;
struct args_vkGetBufferMemoryRequirements2 { VkDevice device; const VkBufferMemoryRequirementsInfo2* pInfo; VkMemoryRequirements2* pMemoryRequirements; };
typedef struct args_vkGetBufferMemoryRequirements2 args_vkGetBufferMemoryRequirements2;
struct args_vkGetImageSparseMemoryRequirements2 { VkDevice device; const VkImageSparseMemoryRequirementsInfo2* pInfo; uint32_t* pSparseMemoryRequirementCount; VkSparseImageMemoryRequirements2* pSparseMemoryRequirements; };
typedef struct args_vkGetImageSparseMemoryRequirements2 args_vkGetImageSparseMemoryRequirements2;
struct args_vkGetPhysicalDeviceFeatures2 { VkPhysicalDevice physicalDevice; VkPhysicalDeviceFeatures2* pFeatures; };
typedef struct args_vkGetPhysicalDeviceFeatures2 args_vkGetPhysicalDeviceFeatures2;
struct args_vkGetPhysicalDeviceProperties2 { VkPhysicalDevice physicalDevice; VkPhysicalDeviceProperties2* pProperties; };
typedef struct args_vkGetPhysicalDeviceProperties2 args_vkGetPhysicalDeviceProperties2;
struct args_vkGetPhysicalDeviceFormatProperties2 { VkPhysicalDevice physicalDevice; VkFormat format; VkFormatProperties2* pFormatProperties; };
typedef struct args_vkGetPhysicalDeviceFormatProperties2 args_vkGetPhysicalDeviceFormatProperties2;
struct args_vkGetPhysicalDeviceImageFormatProperties2 { VkPhysicalDevice physicalDevice; const VkPhysicalDeviceImageFormatInfo2* pImageFormatInfo; VkImageFormatProperties2* pImageFormatProperties; };
typedef struct args_vkGetPhysicalDeviceImageFormatProperties2 args_vkGetPhysicalDeviceImageFormatProperties2;
struct args_vkGetPhysicalDeviceQueueFamilyProperties2 { VkPhysicalDevice physicalDevice; uint32_t* pQueueFamilyPropertyCount; VkQueueFamilyProperties2* pQueueFamilyProperties; };
typedef struct args_vkGetPhysicalDeviceQueueFamilyProperties2 args_vkGetPhysicalDeviceQueueFamilyProperties2;
struct args_vkGetPhysicalDeviceMemoryProperties2 { VkPhysicalDevice physicalDevice; VkPhysicalDeviceMemoryProperties2* pMemoryProperties; };
typedef struct args_vkGetPhysicalDeviceMemoryProperties2 args_vkGetPhysicalDeviceMemoryProperties2;
struct args_vkGetPhysicalDeviceSparseImageFormatProperties2 { VkPhysicalDevice physicalDevice; const VkPhysicalDeviceSparseImageFormatInfo2* pFormatInfo; uint32_t* pPropertyCount; VkSparseImageFormatProperties2* pProperties; };
typedef struct args_vkGetPhysicalDeviceSparseImageFormatProperties2 args_vkGetPhysicalDeviceSparseImageFormatProperties2;
struct args_vkTrimCommandPool { VkDevice device; VkCommandPool commandPool; VkCommandPoolTrimFlags flags; };
typedef struct args_vkTrimCommandPool args_vkTrimCommandPool;
struct args_vkGetDeviceQueue2 { VkDevice device; const VkDeviceQueueInfo2* pQueueInfo; VkQueue* pQueue; };
typedef struct args_vkGetDeviceQueue2 args_vkGetDeviceQueue2;
struct args_vkGetPhysicalDeviceExternalBufferProperties { VkPhysicalDevice physicalDevice; const VkPhysicalDeviceExternalBufferInfo* pExternalBufferInfo; VkExternalBufferProperties* pExternalBufferProperties; };
typedef struct args_vkGetPhysicalDeviceExternalBufferProperties args_vkGetPhysicalDeviceExternalBufferProperties;
struct args_vkGetPhysicalDeviceExternalFenceProperties { VkPhysicalDevice physicalDevice; const VkPhysicalDeviceExternalFenceInfo* pExternalFenceInfo; VkExternalFenceProperties* pExternalFenceProperties; };
typedef struct args_vkGetPhysicalDeviceExternalFenceProperties args_vkGetPhysicalDeviceExternalFenceProperties;
struct args_vkGetPhysicalDeviceExternalSemaphoreProperties { VkPhysicalDevice physicalDevice; const VkPhysicalDeviceExternalSemaphoreInfo* pExternalSemaphoreInfo; VkExternalSemaphoreProperties* pExternalSemaphoreProperties; };
typedef struct args_vkGetPhysicalDeviceExternalSemaphoreProperties args_vkGetPhysicalDeviceExternalSemaphoreProperties;
struct args_vkCmdDispatchBase { VkCommandBuffer commandBuffer; uint32_t baseGroupX; uint32_t baseGroupY; uint32_t baseGroupZ; uint32_t groupCountX; uint32_t groupCountY; uint32_t groupCountZ; };
typedef struct args_vkCmdDispatchBase args_vkCmdDispatchBase;
struct args_vkCreateDescriptorUpdateTemplate { VkDevice device; const VkDescriptorUpdateTemplateCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkDescriptorUpdateTemplate* pDescriptorUpdateTemplate; };
typedef struct args_vkCreateDescriptorUpdateTemplate args_vkCreateDescriptorUpdateTemplate;
struct args_vkDestroyDescriptorUpdateTemplate { VkDevice device; VkDescriptorUpdateTemplate descriptorUpdateTemplate; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyDescriptorUpdateTemplate args_vkDestroyDescriptorUpdateTemplate;
struct args_vkUpdateDescriptorSetWithTemplate { VkDevice device; VkDescriptorSet descriptorSet; VkDescriptorUpdateTemplate descriptorUpdateTemplate; const void* pData; };
typedef struct args_vkUpdateDescriptorSetWithTemplate args_vkUpdateDescriptorSetWithTemplate;
struct args_vkGetDescriptorSetLayoutSupport { VkDevice device; const VkDescriptorSetLayoutCreateInfo* pCreateInfo; VkDescriptorSetLayoutSupport* pSupport; };
typedef struct args_vkGetDescriptorSetLayoutSupport args_vkGetDescriptorSetLayoutSupport;
struct args_vkCreateSamplerYcbcrConversion { VkDevice device; const VkSamplerYcbcrConversionCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkSamplerYcbcrConversion* pYcbcrConversion; };
typedef struct args_vkCreateSamplerYcbcrConversion args_vkCreateSamplerYcbcrConversion;
struct args_vkDestroySamplerYcbcrConversion { VkDevice device; VkSamplerYcbcrConversion ycbcrConversion; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroySamplerYcbcrConversion args_vkDestroySamplerYcbcrConversion;
struct args_vkResetQueryPool { VkDevice device; VkQueryPool queryPool; uint32_t firstQuery; uint32_t queryCount; };
typedef struct args_vkResetQueryPool args_vkResetQueryPool;
struct args_vkGetSemaphoreCounterValue { VkDevice device; VkSemaphore semaphore; uint64_t* pValue; };
typedef struct args_vkGetSemaphoreCounterValue args_vkGetSemaphoreCounterValue;
struct args_vkWaitSemaphores { VkDevice device; const VkSemaphoreWaitInfo* pWaitInfo; uint64_t timeout; };
typedef struct args_vkWaitSemaphores args_vkWaitSemaphores;
struct args_vkSignalSemaphore { VkDevice device; const VkSemaphoreSignalInfo* pSignalInfo; };
typedef struct args_vkSignalSemaphore args_vkSignalSemaphore;
struct args_vkGetBufferDeviceAddress { VkDevice device; const VkBufferDeviceAddressInfo* pInfo; };
typedef struct args_vkGetBufferDeviceAddress args_vkGetBufferDeviceAddress;
struct args_vkGetBufferOpaqueCaptureAddress { VkDevice device; const VkBufferDeviceAddressInfo* pInfo; };
typedef struct args_vkGetBufferOpaqueCaptureAddress args_vkGetBufferOpaqueCaptureAddress;
struct args_vkGetDeviceMemoryOpaqueCaptureAddress { VkDevice device; const VkDeviceMemoryOpaqueCaptureAddressInfo* pInfo; };
typedef struct args_vkGetDeviceMemoryOpaqueCaptureAddress args_vkGetDeviceMemoryOpaqueCaptureAddress;
struct args_vkCmdDrawIndirectCount { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; VkBuffer countBuffer; VkDeviceSize countBufferOffset; uint32_t maxDrawCount; uint32_t stride; };
typedef struct args_vkCmdDrawIndirectCount args_vkCmdDrawIndirectCount;
struct args_vkCmdDrawIndexedIndirectCount { VkCommandBuffer commandBuffer; VkBuffer buffer; VkDeviceSize offset; VkBuffer countBuffer; VkDeviceSize countBufferOffset; uint32_t maxDrawCount; uint32_t stride; };
typedef struct args_vkCmdDrawIndexedIndirectCount args_vkCmdDrawIndexedIndirectCount;
struct args_vkCreateRenderPass2 { VkDevice device; const VkRenderPassCreateInfo2* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkRenderPass* pRenderPass; };
typedef struct args_vkCreateRenderPass2 args_vkCreateRenderPass2;
struct args_vkCmdBeginRenderPass2 { VkCommandBuffer commandBuffer; const VkRenderPassBeginInfo* pRenderPassBegin; const VkSubpassBeginInfo* pSubpassBeginInfo; };
typedef struct args_vkCmdBeginRenderPass2 args_vkCmdBeginRenderPass2;
struct args_vkCmdNextSubpass2 { VkCommandBuffer commandBuffer; const VkSubpassBeginInfo* pSubpassBeginInfo; const VkSubpassEndInfo* pSubpassEndInfo; };
typedef struct args_vkCmdNextSubpass2 args_vkCmdNextSubpass2;
struct args_vkCmdEndRenderPass2 { VkCommandBuffer commandBuffer; const VkSubpassEndInfo* pSubpassEndInfo; };
typedef struct args_vkCmdEndRenderPass2 args_vkCmdEndRenderPass2;
struct args_vkGetPhysicalDeviceToolProperties { VkPhysicalDevice physicalDevice; uint32_t* pToolCount; VkPhysicalDeviceToolProperties* pToolProperties; };
typedef struct args_vkGetPhysicalDeviceToolProperties args_vkGetPhysicalDeviceToolProperties;
struct args_vkCreatePrivateDataSlot { VkDevice device; const VkPrivateDataSlotCreateInfo* pCreateInfo; const VkAllocationCallbacks* pAllocator; VkPrivateDataSlot* pPrivateDataSlot; };
typedef struct args_vkCreatePrivateDataSlot args_vkCreatePrivateDataSlot;
struct args_vkDestroyPrivateDataSlot { VkDevice device; VkPrivateDataSlot privateDataSlot; const VkAllocationCallbacks* pAllocator; };
typedef struct args_vkDestroyPrivateDataSlot args_vkDestroyPrivateDataSlot;
struct args_vkSetPrivateData { VkDevice device; VkObjectType objectType; uint64_t objectHandle; VkPrivateDataSlot privateDataSlot; uint64_t data; };
typedef struct args_vkSetPrivateData args_vkSetPrivateData;
struct args_vkGetPrivateData { VkDevice device; VkObjectType objectType; uint64_t objectHandle; VkPrivateDataSlot privateDataSlot; uint64_t* pData; };
typedef struct args_vkGetPrivateData args_vkGetPrivateData;
struct args_vkCmdPipelineBarrier2 { VkCommandBuffer commandBuffer; const VkDependencyInfo* pDependencyInfo; };
typedef struct args_vkCmdPipelineBarrier2 args_vkCmdPipelineBarrier2;
struct args_vkCmdWriteTimestamp2 { VkCommandBuffer commandBuffer; VkPipelineStageFlags2 stage; VkQueryPool queryPool; uint32_t query; };
typedef struct args_vkCmdWriteTimestamp2 args_vkCmdWriteTimestamp2;
struct args_vkQueueSubmit2 { VkQueue queue; uint32_t submitCount; const VkSubmitInfo2* pSubmits; VkFence fence; };
typedef struct args_vkQueueSubmit2 args_vkQueueSubmit2;
struct args_vkCmdCopyBuffer2 { VkCommandBuffer commandBuffer; const VkCopyBufferInfo2* pCopyBufferInfo; };
typedef struct args_vkCmdCopyBuffer2 args_vkCmdCopyBuffer2;
struct args_vkCmdCopyImage2 { VkCommandBuffer commandBuffer; const VkCopyImageInfo2* pCopyImageInfo; };
typedef struct args_vkCmdCopyImage2 args_vkCmdCopyImage2;
struct args_vkCmdCopyBufferToImage2 { VkCommandBuffer commandBuffer; const VkCopyBufferToImageInfo2* pCopyBufferToImageInfo; };
typedef struct args_vkCmdCopyBufferToImage2 args_vkCmdCopyBufferToImage2;
struct args_vkCmdCopyImageToBuffer2 { VkCommandBuffer commandBuffer; const VkCopyImageToBufferInfo2* pCopyImageToBufferInfo; };
typedef struct args_vkCmdCopyImageToBuffer2 args_vkCmdCopyImageToBuffer2;
struct args_vkGetDeviceBufferMemoryRequirements { VkDevice device; const VkDeviceBufferMemoryRequirements* pInfo; VkMemoryRequirements2* pMemoryRequirements; };
typedef struct args_vkGetDeviceBufferMemoryRequirements args_vkGetDeviceBufferMemoryRequirements;
struct args_vkGetDeviceImageMemoryRequirements { VkDevice device; const VkDeviceImageMemoryRequirements* pInfo; VkMemoryRequirements2* pMemoryRequirements; };
typedef struct args_vkGetDeviceImageMemoryRequirements args_vkGetDeviceImageMemoryRequirements;
struct args_vkGetDeviceImageSparseMemoryRequirements { VkDevice device; const VkDeviceImageMemoryRequirements* pInfo; uint32_t* pSparseMemoryRequirementCount; VkSparseImageMemoryRequirements2* pSparseMemoryRequirements; };
typedef struct args_vkGetDeviceImageSparseMemoryRequirements args_vkGetDeviceImageSparseMemoryRequirements;
struct args_vkCmdSetEvent2 { VkCommandBuffer commandBuffer; VkEvent event; const VkDependencyInfo* pDependencyInfo; };
typedef struct args_vkCmdSetEvent2 args_vkCmdSetEvent2;
struct args_vkCmdResetEvent2 { VkCommandBuffer commandBuffer; VkEvent event; VkPipelineStageFlags2 stageMask; };
typedef struct args_vkCmdResetEvent2 args_vkCmdResetEvent2;
struct args_vkCmdWaitEvents2 { VkCommandBuffer commandBuffer; uint32_t eventCount; const VkEvent* pEvents; const VkDependencyInfo* pDependencyInfos; };
typedef struct args_vkCmdWaitEvents2 args_vkCmdWaitEvents2;
struct args_vkCmdBlitImage2 { VkCommandBuffer commandBuffer; const VkBlitImageInfo2* pBlitImageInfo; };
typedef struct args_vkCmdBlitImage2 args_vkCmdBlitImage2;
struct args_vkCmdResolveImage2 { VkCommandBuffer commandBuffer; const VkResolveImageInfo2* pResolveImageInfo; };
typedef struct args_vkCmdResolveImage2 args_vkCmdResolveImage2;
struct args_vkCmdBeginRendering { VkCommandBuffer commandBuffer; const VkRenderingInfo* pRenderingInfo; };
typedef struct args_vkCmdBeginRendering args_vkCmdBeginRendering;
struct args_vkCmdEndRendering { VkCommandBuffer commandBuffer; };
typedef struct args_vkCmdEndRendering args_vkCmdEndRendering;
struct args_vkCmdSetCullMode { VkCommandBuffer commandBuffer; VkCullModeFlags cullMode; };
typedef struct args_vkCmdSetCullMode args_vkCmdSetCullMode;
struct args_vkCmdSetFrontFace { VkCommandBuffer commandBuffer; VkFrontFace frontFace; };
typedef struct args_vkCmdSetFrontFace args_vkCmdSetFrontFace;
struct args_vkCmdSetPrimitiveTopology { VkCommandBuffer commandBuffer; VkPrimitiveTopology primitiveTopology; };
typedef struct args_vkCmdSetPrimitiveTopology args_vkCmdSetPrimitiveTopology;
struct args_vkCmdSetViewportWithCount { VkCommandBuffer commandBuffer; uint32_t viewportCount; const VkViewport* pViewports; };
typedef struct args_vkCmdSetViewportWithCount args_vkCmdSetViewportWithCount;
struct args_vkCmdSetScissorWithCount { VkCommandBuffer commandBuffer; uint32_t scissorCount; const VkRect2D* pScissors; };
typedef struct args_vkCmdSetScissorWithCount args_vkCmdSetScissorWithCount;
struct args_vkCmdBindVertexBuffers2 { VkCommandBuffer commandBuffer; uint32_t firstBinding; uint32_t bindingCount; const VkBuffer* pBuffers; const VkDeviceSize* pOffsets; const VkDeviceSize* pSizes; const VkDeviceSize* pStrides; };
typedef struct args_vkCmdBindVertexBuffers2 args_vkCmdBindVertexBuffers2;
struct args_vkCmdSetDepthTestEnable { VkCommandBuffer commandBuffer; VkBool32 depthTestEnable; };
typedef struct args_vkCmdSetDepthTestEnable args_vkCmdSetDepthTestEnable;
struct args_vkCmdSetDepthWriteEnable { VkCommandBuffer commandBuffer; VkBool32 depthWriteEnable; };
typedef struct args_vkCmdSetDepthWriteEnable args_vkCmdSetDepthWriteEnable;
struct args_vkCmdSetDepthCompareOp { VkCommandBuffer commandBuffer; VkCompareOp depthCompareOp; };
typedef struct args_vkCmdSetDepthCompareOp args_vkCmdSetDepthCompareOp;
struct args_vkCmdSetDepthBoundsTestEnable { VkCommandBuffer commandBuffer; VkBool32 depthBoundsTestEnable; };
typedef struct args_vkCmdSetDepthBoundsTestEnable args_vkCmdSetDepthBoundsTestEnable;
struct args_vkCmdSetStencilTestEnable { VkCommandBuffer commandBuffer; VkBool32 stencilTestEnable; };
typedef struct args_vkCmdSetStencilTestEnable args_vkCmdSetStencilTestEnable;
struct args_vkCmdSetStencilOp { VkCommandBuffer commandBuffer; VkStencilFaceFlags faceMask; VkStencilOp failOp; VkStencilOp passOp; VkStencilOp depthFailOp; VkCompareOp compareOp; };
typedef struct args_vkCmdSetStencilOp args_vkCmdSetStencilOp;
struct args_vkCmdSetRasterizerDiscardEnable { VkCommandBuffer commandBuffer; VkBool32 rasterizerDiscardEnable; };
typedef struct args_vkCmdSetRasterizerDiscardEnable args_vkCmdSetRasterizerDiscardEnable;
struct args_vkCmdSetDepthBiasEnable { VkCommandBuffer commandBuffer; VkBool32 depthBiasEnable; };
typedef struct args_vkCmdSetDepthBiasEnable args_vkCmdSetDepthBiasEnable;
struct args_vkCmdSetPrimitiveRestartEnable { VkCommandBuffer commandBuffer; VkBool32 primitiveRestartEnable; };
typedef struct args_vkCmdSetPrimitiveRestartEnable args_vkCmdSetPrimitiveRestartEnable;
struct args_vkCmdSetDepthClampEnableEXT { VkCommandBuffer commandBuffer; VkBool32 depthClampEnable; };
typedef struct args_vkCmdSetDepthClampEnableEXT args_vkCmdSetDepthClampEnableEXT;
struct args_vkCmdSetPolygonModeEXT { VkCommandBuffer commandBuffer; VkPolygonMode polygonMode; };
typedef struct args_vkCmdSetPolygonModeEXT args_vkCmdSetPolygonModeEXT;
struct args_vkCmdSetRasterizationSamplesEXT { VkCommandBuffer commandBuffer; VkSampleCountFlagBits rasterizationSamples; };
typedef struct args_vkCmdSetRasterizationSamplesEXT args_vkCmdSetRasterizationSamplesEXT;
struct args_vkCmdSetSampleMaskEXT { VkCommandBuffer commandBuffer; VkSampleCountFlagBits samples; const VkSampleMask* pSampleMask; };
typedef struct args_vkCmdSetSampleMaskEXT args_vkCmdSetSampleMaskEXT;
struct args_vkCmdSetAlphaToCoverageEnableEXT { VkCommandBuffer commandBuffer; VkBool32 alphaToCoverageEnable; };
typedef struct args_vkCmdSetAlphaToCoverageEnableEXT args_vkCmdSetAlphaToCoverageEnableEXT;
struct args_vkCmdSetAlphaToOneEnableEXT { VkCommandBuffer commandBuffer; VkBool32 alphaToOneEnable; };
typedef struct args_vkCmdSetAlphaToOneEnableEXT args_vkCmdSetAlphaToOneEnableEXT;
struct args_vkCmdSetLogicOpEnableEXT { VkCommandBuffer commandBuffer; VkBool32 logicOpEnable; };
typedef struct args_vkCmdSetLogicOpEnableEXT args_vkCmdSetLogicOpEnableEXT;
struct args_vkCmdSetColorBlendEnableEXT { VkCommandBuffer commandBuffer; uint32_t firstAttachment; uint32_t attachmentCount; const VkBool32* pColorBlendEnables; };
typedef struct args_vkCmdSetColorBlendEnableEXT args_vkCmdSetColorBlendEnableEXT;
struct args_vkCmdSetColorBlendEquationEXT { VkCommandBuffer commandBuffer; uint32_t firstAttachment; uint32_t attachmentCount; const VkColorBlendEquationEXT* pColorBlendEquations; };
typedef struct args_vkCmdSetColorBlendEquationEXT args_vkCmdSetColorBlendEquationEXT;
struct args_vkCmdSetColorWriteMaskEXT { VkCommandBuffer commandBuffer; uint32_t firstAttachment; uint32_t attachmentCount; const VkColorComponentFlags* pColorWriteMasks; };
typedef struct args_vkCmdSetColorWriteMaskEXT args_vkCmdSetColorWriteMaskEXT;
struct args_vkCmdSetTessellationDomainOriginEXT { VkCommandBuffer commandBuffer; VkTessellationDomainOrigin domainOrigin; };
typedef struct args_vkCmdSetTessellationDomainOriginEXT args_vkCmdSetTessellationDomainOriginEXT;
struct args_vkCmdSetSampleLocationsEnableEXT { VkCommandBuffer commandBuffer; VkBool32 sampleLocationsEnable; };
typedef struct args_vkCmdSetSampleLocationsEnableEXT args_vkCmdSetSampleLocationsEnableEXT;
struct args_vkCmdSetLineRasterizationModeEXT { VkCommandBuffer commandBuffer; VkLineRasterizationModeEXT lineRasterizationMode; };
typedef struct args_vkCmdSetLineRasterizationModeEXT args_vkCmdSetLineRasterizationModeEXT;
struct args_vkCmdSetLineStippleEnableEXT { VkCommandBuffer commandBuffer; VkBool32 stippledLineEnable; };
typedef struct args_vkCmdSetLineStippleEnableEXT args_vkCmdSetLineStippleEnableEXT;
struct args_vkCmdSetDepthClipNegativeOneToOneEXT { VkCommandBuffer commandBuffer; VkBool32 negativeOneToOne; };
typedef struct args_vkCmdSetDepthClipNegativeOneToOneEXT args_vkCmdSetDepthClipNegativeOneToOneEXT;
struct args_vkCmdSetSampleLocationsEXT { VkCommandBuffer commandBuffer; const VkSampleLocationsInfoEXT* pSampleLocationsInfo; };
typedef struct args_vkCmdSetSampleLocationsEXT args_vkCmdSetSampleLocationsEXT;
struct args_vkGetPhysicalDeviceMultisamplePropertiesEXT { VkPhysicalDevice physicalDevice; VkSampleCountFlagBits samples; VkMultisamplePropertiesEXT* pMultisampleProperties; };
typedef struct args_vkGetPhysicalDeviceMultisamplePropertiesEXT args_vkGetPhysicalDeviceMultisamplePropertiesEXT;
struct args_vkGetMemoryHostPointerPropertiesEXT { VkDevice device; VkExternalMemoryHandleTypeFlagBits handleType; const void* pHostPointer; VkMemoryHostPointerPropertiesEXT* pMemoryHostPointerProperties; };
typedef struct args_vkGetMemoryHostPointerPropertiesEXT args_vkGetMemoryHostPointerPropertiesEXT;
enum {
    C_vkCreateInstance,
    C_vkDestroyInstance,
    C_vkEnumeratePhysicalDevices,
    C_vkGetPhysicalDeviceFeatures,
    C_vkGetPhysicalDeviceFormatProperties,
    C_vkGetPhysicalDeviceImageFormatProperties,
    C_vkGetPhysicalDeviceProperties,
    C_vkGetPhysicalDeviceQueueFamilyProperties,
    C_vkGetPhysicalDeviceMemoryProperties,
    C_vkGetInstanceProcAddr,
    C_vkGetDeviceProcAddr,
    C_vkCreateDevice,
    C_vkDestroyDevice,
    C_vkEnumerateInstanceExtensionProperties,
    C_vkEnumerateDeviceExtensionProperties,
    C_vkEnumerateInstanceLayerProperties,
    C_vkEnumerateDeviceLayerProperties,
    C_vkGetDeviceQueue,
    C_vkQueueSubmit,
    C_vkQueueWaitIdle,
    C_vkDeviceWaitIdle,
    C_vkAllocateMemory,
    C_vkFreeMemory,
    C_vkMapMemory,
    C_vkUnmapMemory,
    C_vkFlushMappedMemoryRanges,
    C_vkInvalidateMappedMemoryRanges,
    C_vkGetDeviceMemoryCommitment,
    C_vkBindBufferMemory,
    C_vkBindImageMemory,
    C_vkGetBufferMemoryRequirements,
    C_vkGetImageMemoryRequirements,
    C_vkGetImageSparseMemoryRequirements,
    C_vkGetPhysicalDeviceSparseImageFormatProperties,
    C_vkQueueBindSparse,
    C_vkCreateFence,
    C_vkDestroyFence,
    C_vkResetFences,
    C_vkGetFenceStatus,
    C_vkWaitForFences,
    C_vkCreateSemaphore,
    C_vkDestroySemaphore,
    C_vkCreateQueryPool,
    C_vkDestroyQueryPool,
    C_vkGetQueryPoolResults,
    C_vkCreateBuffer,
    C_vkDestroyBuffer,
    C_vkCreateImage,
    C_vkDestroyImage,
    C_vkGetImageSubresourceLayout,
    C_vkCreateImageView,
    C_vkDestroyImageView,
    C_vkCreateCommandPool,
    C_vkDestroyCommandPool,
    C_vkResetCommandPool,
    C_vkAllocateCommandBuffers,
    C_vkFreeCommandBuffers,
    C_vkBeginCommandBuffer,
    C_vkEndCommandBuffer,
    C_vkResetCommandBuffer,
    C_vkCmdCopyBuffer,
    C_vkCmdCopyImage,
    C_vkCmdCopyBufferToImage,
    C_vkCmdCopyImageToBuffer,
    C_vkCmdUpdateBuffer,
    C_vkCmdFillBuffer,
    C_vkCmdPipelineBarrier,
    C_vkCmdBeginQuery,
    C_vkCmdEndQuery,
    C_vkCmdResetQueryPool,
    C_vkCmdWriteTimestamp,
    C_vkCmdCopyQueryPoolResults,
    C_vkCmdExecuteCommands,
    C_vkCreateEvent,
    C_vkDestroyEvent,
    C_vkGetEventStatus,
    C_vkSetEvent,
    C_vkResetEvent,
    C_vkCreateBufferView,
    C_vkDestroyBufferView,
    C_vkCreateShaderModule,
    C_vkDestroyShaderModule,
    C_vkCreatePipelineCache,
    C_vkDestroyPipelineCache,
    C_vkGetPipelineCacheData,
    C_vkMergePipelineCaches,
    C_vkCreateComputePipelines,
    C_vkDestroyPipeline,
    C_vkCreatePipelineLayout,
    C_vkDestroyPipelineLayout,
    C_vkCreateSampler,
    C_vkDestroySampler,
    C_vkCreateDescriptorSetLayout,
    C_vkDestroyDescriptorSetLayout,
    C_vkCreateDescriptorPool,
    C_vkDestroyDescriptorPool,
    C_vkResetDescriptorPool,
    C_vkAllocateDescriptorSets,
    C_vkFreeDescriptorSets,
    C_vkUpdateDescriptorSets,
    C_vkCmdBindPipeline,
    C_vkCmdBindDescriptorSets,
    C_vkCmdClearColorImage,
    C_vkCmdDispatch,
    C_vkCmdDispatchIndirect,
    C_vkCmdSetEvent,
    C_vkCmdResetEvent,
    C_vkCmdWaitEvents,
    C_vkCmdPushConstants,
    C_vkCreateGraphicsPipelines,
    C_vkCreateFramebuffer,
    C_vkDestroyFramebuffer,
    C_vkCreateRenderPass,
    C_vkDestroyRenderPass,
    C_vkGetRenderAreaGranularity,
    C_vkCmdSetViewport,
    C_vkCmdSetScissor,
    C_vkCmdSetLineWidth,
    C_vkCmdSetDepthBias,
    C_vkCmdSetBlendConstants,
    C_vkCmdSetDepthBounds,
    C_vkCmdSetStencilCompareMask,
    C_vkCmdSetStencilWriteMask,
    C_vkCmdSetStencilReference,
    C_vkCmdBindIndexBuffer,
    C_vkCmdBindVertexBuffers,
    C_vkCmdDraw,
    C_vkCmdDrawIndexed,
    C_vkCmdDrawIndirect,
    C_vkCmdDrawIndexedIndirect,
    C_vkCmdBlitImage,
    C_vkCmdClearDepthStencilImage,
    C_vkCmdClearAttachments,
    C_vkCmdResolveImage,
    C_vkCmdBeginRenderPass,
    C_vkCmdNextSubpass,
    C_vkCmdEndRenderPass,
    C_vkEnumerateInstanceVersion,
    C_vkBindBufferMemory2,
    C_vkBindImageMemory2,
    C_vkGetDeviceGroupPeerMemoryFeatures,
    C_vkCmdSetDeviceMask,
    C_vkEnumeratePhysicalDeviceGroups,
    C_vkGetImageMemoryRequirements2,
    C_vkGetBufferMemoryRequirements2,
    C_vkGetImageSparseMemoryRequirements2,
    C_vkGetPhysicalDeviceFeatures2,
    C_vkGetPhysicalDeviceProperties2,
    C_vkGetPhysicalDeviceFormatProperties2,
    C_vkGetPhysicalDeviceImageFormatProperties2,
    C_vkGetPhysicalDeviceQueueFamilyProperties2,
    C_vkGetPhysicalDeviceMemoryProperties2,
    C_vkGetPhysicalDeviceSparseImageFormatProperties2,
    C_vkTrimCommandPool,
    C_vkGetDeviceQueue2,
    C_vkGetPhysicalDeviceExternalBufferProperties,
    C_vkGetPhysicalDeviceExternalFenceProperties,
    C_vkGetPhysicalDeviceExternalSemaphoreProperties,
    C_vkCmdDispatchBase,
    C_vkCreateDescriptorUpdateTemplate,
    C_vkDestroyDescriptorUpdateTemplate,
    C_vkUpdateDescriptorSetWithTemplate,
    C_vkGetDescriptorSetLayoutSupport,
    C_vkCreateSamplerYcbcrConversion,
    C_vkDestroySamplerYcbcrConversion,
    C_vkResetQueryPool,
    C_vkGetSemaphoreCounterValue,
    C_vkWaitSemaphores,
    C_vkSignalSemaphore,
    C_vkGetBufferDeviceAddress,
    C_vkGetBufferOpaqueCaptureAddress,
    C_vkGetDeviceMemoryOpaqueCaptureAddress,
    C_vkCmdDrawIndirectCount,
    C_vkCmdDrawIndexedIndirectCount,
    C_vkCreateRenderPass2,
    C_vkCmdBeginRenderPass2,
    C_vkCmdNextSubpass2,
    C_vkCmdEndRenderPass2,
    C_vkGetPhysicalDeviceToolProperties,
    C_vkCreatePrivateDataSlot,
    C_vkDestroyPrivateDataSlot,
    C_vkSetPrivateData,
    C_vkGetPrivateData,
    C_vkCmdPipelineBarrier2,
    C_vkCmdWriteTimestamp2,
    C_vkQueueSubmit2,
    C_vkCmdCopyBuffer2,
    C_vkCmdCopyImage2,
    C_vkCmdCopyBufferToImage2,
    C_vkCmdCopyImageToBuffer2,
    C_vkGetDeviceBufferMemoryRequirements,
    C_vkGetDeviceImageMemoryRequirements,
    C_vkGetDeviceImageSparseMemoryRequirements,
    C_vkCmdSetEvent2,
    C_vkCmdResetEvent2,
    C_vkCmdWaitEvents2,
    C_vkCmdBlitImage2,
    C_vkCmdResolveImage2,
    C_vkCmdBeginRendering,
    C_vkCmdEndRendering,
    C_vkCmdSetCullMode,
    C_vkCmdSetFrontFace,
    C_vkCmdSetPrimitiveTopology,
    C_vkCmdSetViewportWithCount,
    C_vkCmdSetScissorWithCount,
    C_vkCmdBindVertexBuffers2,
    C_vkCmdSetDepthTestEnable,
    C_vkCmdSetDepthWriteEnable,
    C_vkCmdSetDepthCompareOp,
    C_vkCmdSetDepthBoundsTestEnable,
    C_vkCmdSetStencilTestEnable,
    C_vkCmdSetStencilOp,
    C_vkCmdSetRasterizerDiscardEnable,
    C_vkCmdSetDepthBiasEnable,
    C_vkCmdSetPrimitiveRestartEnable,
    C_vkCmdSetDepthClampEnableEXT,
    C_vkCmdSetPolygonModeEXT,
    C_vkCmdSetRasterizationSamplesEXT,
    C_vkCmdSetSampleMaskEXT,
    C_vkCmdSetAlphaToCoverageEnableEXT,
    C_vkCmdSetAlphaToOneEnableEXT,
    C_vkCmdSetLogicOpEnableEXT,
    C_vkCmdSetColorBlendEnableEXT,
    C_vkCmdSetColorBlendEquationEXT,
    C_vkCmdSetColorWriteMaskEXT,
    C_vkCmdSetTessellationDomainOriginEXT,
    C_vkCmdSetSampleLocationsEnableEXT,
    C_vkCmdSetLineRasterizationModeEXT,
    C_vkCmdSetLineStippleEnableEXT,
    C_vkCmdSetDepthClipNegativeOneToOneEXT,
    C_vkCmdSetSampleLocationsEXT,
    C_vkGetPhysicalDeviceMultisamplePropertiesEXT,
    C_vkGetMemoryHostPointerPropertiesEXT,
    COMMAND_COUNT
};
enum {
    H_VkInstance = 0,
    H_VkPhysicalDevice = 1,
    H_VkDevice = 2,
    H_VkQueue = 3,
    H_VkSemaphore = 4,
    H_VkCommandBuffer = 5,
    H_VkFence = 6,
    H_VkDeviceMemory = 7,
    H_VkBuffer = 8,
    H_VkImage = 9,
    H_VkQueryPool = 10,
    H_VkImageView = 11,
    H_VkCommandPool = 12,
    H_VkRenderPass = 13,
    H_VkFramebuffer = 14,
    H_VkEvent = 15,
    H_VkBufferView = 16,
    H_VkShaderModule = 17,
    H_VkPipelineCache = 18,
    H_VkPipelineLayout = 19,
    H_VkPipeline = 20,
    H_VkDescriptorSetLayout = 21,
    H_VkSampler = 22,
    H_VkDescriptorPool = 23,
    H_VkDescriptorSet = 24,
    H_VkDescriptorUpdateTemplate = 25,
    H_VkSamplerYcbcrConversion = 26,
    H_VkPrivateDataSlot = 27,
    H_VkSwapchainKHR = 28,
    H_VkSurfaceKHR = 29,
    HANDLE_COUNT
};
enum { SHAPE_COUNT = 274 };
static const struct field fields[] = {
    {offsetof(VkApplicationInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkApplicationInfo, pApplicationName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(VkApplicationInfo, pEngineName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(VkInstanceCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkInstanceCreateInfo, pApplicationInfo), SHAPES, 0, ONE, ALWAYS, 0, sizeof(VkApplicationInfo), 0, 0},
    {offsetof(VkInstanceCreateInfo, ppEnabledLayerNames), TEXTS, 0, WORD, ALWAYS, 0, sizeof(char), offsetof(VkInstanceCreateInfo, enabledLayerCount), 0},
    {offsetof(VkInstanceCreateInfo, ppEnabledExtensionNames), TEXTS, 0, WORD, ALWAYS, 0, sizeof(char), offsetof(VkInstanceCreateInfo, enabledExtensionCount), 0},
    {offsetof(VkDeviceQueueCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceQueueCreateInfo, pQueuePriorities), PLAIN, 0, WORD, ALWAYS, 0, sizeof(float), offsetof(VkDeviceQueueCreateInfo, queueCount), 0},
    {offsetof(VkDeviceCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceCreateInfo, pQueueCreateInfos), SHAPES, 0, WORD, ALWAYS, 2, sizeof(VkDeviceQueueCreateInfo), offsetof(VkDeviceCreateInfo, queueCreateInfoCount), 0},
    {offsetof(VkDeviceCreateInfo, ppEnabledLayerNames), TEXTS, 0, WORD, ALWAYS, 0, sizeof(char), offsetof(VkDeviceCreateInfo, enabledLayerCount), 0},
    {offsetof(VkDeviceCreateInfo, ppEnabledExtensionNames), TEXTS, 0, WORD, ALWAYS, 0, sizeof(char), offsetof(VkDeviceCreateInfo, enabledExtensionCount), 0},
    {offsetof(VkDeviceCreateInfo, pEnabledFeatures), PLAIN, 0, ONE, ALWAYS, 0, sizeof(VkPhysicalDeviceFeatures), 0, 0},
    {offsetof(VkSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubmitInfo, pWaitSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkSubmitInfo, waitSemaphoreCount), 0},
    {offsetof(VkSubmitInfo, pWaitDstStageMask), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkPipelineStageFlags), offsetof(VkSubmitInfo, waitSemaphoreCount), 0},
    {offsetof(VkSubmitInfo, pCommandBuffers), HANDLES, 0, WORD, ALWAYS, 5, sizeof(VkCommandBuffer), offsetof(VkSubmitInfo, commandBufferCount), 0},
    {offsetof(VkSubmitInfo, pSignalSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkSubmitInfo, signalSemaphoreCount), 0},
    {offsetof(VkMemoryAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMappedMemoryRange, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMappedMemoryRange, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkMappedMemoryRange *)0)->memory) / 8, 0, 0},
    {offsetof(VkSparseMemoryBind, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkSparseMemoryBind *)0)->memory) / 8, 0, 0},
    {offsetof(VkSparseBufferMemoryBindInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkSparseBufferMemoryBindInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkSparseBufferMemoryBindInfo, pBinds), SHAPES, 0, WORD, ALWAYS, 7, sizeof(VkSparseMemoryBind), offsetof(VkSparseBufferMemoryBindInfo, bindCount), 0},
    {offsetof(VkSparseImageOpaqueMemoryBindInfo, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkSparseImageOpaqueMemoryBindInfo *)0)->image) / 8, 0, 0},
    {offsetof(VkSparseImageOpaqueMemoryBindInfo, pBinds), SHAPES, 0, WORD, ALWAYS, 7, sizeof(VkSparseMemoryBind), offsetof(VkSparseImageOpaqueMemoryBindInfo, bindCount), 0},
    {offsetof(VkSparseImageMemoryBind, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkSparseImageMemoryBind *)0)->memory) / 8, 0, 0},
    {offsetof(VkSparseImageMemoryBindInfo, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkSparseImageMemoryBindInfo *)0)->image) / 8, 0, 0},
    {offsetof(VkSparseImageMemoryBindInfo, pBinds), SHAPES, 0, WORD, ALWAYS, 10, sizeof(VkSparseImageMemoryBind), offsetof(VkSparseImageMemoryBindInfo, bindCount), 0},
    {offsetof(VkBindSparseInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindSparseInfo, pWaitSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkBindSparseInfo, waitSemaphoreCount), 0},
    {offsetof(VkBindSparseInfo, pBufferBinds), SHAPES, 0, WORD, ALWAYS, 8, sizeof(VkSparseBufferMemoryBindInfo), offsetof(VkBindSparseInfo, bufferBindCount), 0},
    {offsetof(VkBindSparseInfo, pImageOpaqueBinds), SHAPES, 0, WORD, ALWAYS, 9, sizeof(VkSparseImageOpaqueMemoryBindInfo), offsetof(VkBindSparseInfo, imageOpaqueBindCount), 0},
    {offsetof(VkBindSparseInfo, pImageBinds), SHAPES, 0, WORD, ALWAYS, 11, sizeof(VkSparseImageMemoryBindInfo), offsetof(VkBindSparseInfo, imageBindCount), 0},
    {offsetof(VkBindSparseInfo, pSignalSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkBindSparseInfo, signalSemaphoreCount), 0},
    {offsetof(VkFenceCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSemaphoreCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkQueryPoolCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferCreateInfo, pQueueFamilyIndices), PLAIN, 0, WORD, WHEN_SHARED_BUFFER, 0, sizeof(uint32_t), offsetof(VkBufferCreateInfo, queueFamilyIndexCount), 0},
    {offsetof(VkImageCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageCreateInfo, pQueueFamilyIndices), PLAIN, 0, WORD, WHEN_SHARED_IMAGE, 0, sizeof(uint32_t), offsetof(VkImageCreateInfo, queueFamilyIndexCount), 0},
    {offsetof(VkImageViewCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageViewCreateInfo, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkImageViewCreateInfo *)0)->image) / 8, 0, 0},
    {offsetof(VkCommandPoolCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferAllocateInfo, commandPool), HANDLE, 0, ONE, ALWAYS, 12, sizeof(((VkCommandBufferAllocateInfo *)0)->commandPool) / 8, 0, 0},
    {offsetof(VkCommandBufferInheritanceInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferInheritanceInfo, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((VkCommandBufferInheritanceInfo *)0)->renderPass) / 8, 0, 0},
    {offsetof(VkCommandBufferInheritanceInfo, framebuffer), HANDLE, 0, ONE, ALWAYS, 14, sizeof(((VkCommandBufferInheritanceInfo *)0)->framebuffer) / 8, 0, 0},
    {offsetof(VkCommandBufferBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferBeginInfo, pInheritanceInfo), SHAPES, 0, ONE, ALWAYS, 21, sizeof(VkCommandBufferInheritanceInfo), 0, 0},
    {offsetof(VkMemoryBarrier, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryBarrier, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryBarrier, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBufferMemoryBarrier *)0)->buffer) / 8, 0, 0},
    {offsetof(VkImageMemoryBarrier, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageMemoryBarrier, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkImageMemoryBarrier *)0)->image) / 8, 0, 0},
    {offsetof(VkEventCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferViewCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferViewCreateInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBufferViewCreateInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkShaderModuleCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkShaderModuleCreateInfo, pCode), PLAIN, 0, LONG, ALWAYS, 0, 1, offsetof(VkShaderModuleCreateInfo, codeSize), 0},
    {offsetof(VkPipelineCacheCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineCacheCreateInfo, pInitialData), PLAIN, 0, LONG, ALWAYS, 0, 1, offsetof(VkPipelineCacheCreateInfo, initialDataSize), 0},
    {offsetof(VkSpecializationInfo, pMapEntries), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkSpecializationMapEntry), offsetof(VkSpecializationInfo, mapEntryCount), 0},
    {offsetof(VkSpecializationInfo, pData), PLAIN, 0, LONG, ALWAYS, 0, 1, offsetof(VkSpecializationInfo, dataSize), 0},
    {offsetof(VkPipelineShaderStageCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineShaderStageCreateInfo, module), HANDLE, 0, ONE, ALWAYS, 17, sizeof(((VkPipelineShaderStageCreateInfo *)0)->module) / 8, 0, 0},
    {offsetof(VkPipelineShaderStageCreateInfo, pName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(VkPipelineShaderStageCreateInfo, pSpecializationInfo), SHAPES, 0, ONE, ALWAYS, 30, sizeof(VkSpecializationInfo), 0, 0},
    {offsetof(VkComputePipelineCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkComputePipelineCreateInfo, stage), INSIDE, 0, ONE, ALWAYS, 31, sizeof(((VkComputePipelineCreateInfo *)0)->stage) / sizeof(VkPipelineShaderStageCreateInfo), 0, 0},
    {offsetof(VkComputePipelineCreateInfo, layout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((VkComputePipelineCreateInfo *)0)->layout) / 8, 0, 0},
    {offsetof(VkComputePipelineCreateInfo, basePipelineHandle), HANDLE, 0, ONE, ALWAYS, 20, sizeof(((VkComputePipelineCreateInfo *)0)->basePipelineHandle) / 8, 0, 0},
    {offsetof(VkPipelineLayoutCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineLayoutCreateInfo, pSetLayouts), HANDLES, 0, WORD, ALWAYS, 21, sizeof(VkDescriptorSetLayout), offsetof(VkPipelineLayoutCreateInfo, setLayoutCount), 0},
    {offsetof(VkPipelineLayoutCreateInfo, pPushConstantRanges), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkPushConstantRange), offsetof(VkPipelineLayoutCreateInfo, pushConstantRangeCount), 0},
    {offsetof(VkSamplerCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetLayoutBinding, pImmutableSamplers), HANDLES, 0, WORD, WHEN_SAMPLER, 22, sizeof(VkSampler), offsetof(VkDescriptorSetLayoutBinding, descriptorCount), 0},
    {offsetof(VkDescriptorSetLayoutCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetLayoutCreateInfo, pBindings), SHAPES, 0, WORD, ALWAYS, 35, sizeof(VkDescriptorSetLayoutBinding), offsetof(VkDescriptorSetLayoutCreateInfo, bindingCount), 0},
    {offsetof(VkDescriptorPoolCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorPoolCreateInfo, pPoolSizes), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDescriptorPoolSize), offsetof(VkDescriptorPoolCreateInfo, poolSizeCount), 0},
    {offsetof(VkDescriptorSetAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetAllocateInfo, descriptorPool), HANDLE, 0, ONE, ALWAYS, 23, sizeof(((VkDescriptorSetAllocateInfo *)0)->descriptorPool) / 8, 0, 0},
    {offsetof(VkDescriptorSetAllocateInfo, pSetLayouts), HANDLES, 0, WORD, ALWAYS, 21, sizeof(VkDescriptorSetLayout), offsetof(VkDescriptorSetAllocateInfo, descriptorSetCount), 0},
    {offsetof(VkDescriptorImageInfo, sampler), HANDLE, 0, ONE, ALWAYS, 22, sizeof(((VkDescriptorImageInfo *)0)->sampler) / 8, 0, 0},
    {offsetof(VkDescriptorImageInfo, imageView), HANDLE, 0, ONE, ALWAYS, 11, sizeof(((VkDescriptorImageInfo *)0)->imageView) / 8, 0, 0},
    {offsetof(VkDescriptorBufferInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkDescriptorBufferInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkWriteDescriptorSet, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkWriteDescriptorSet, dstSet), HANDLE, 0, ONE, ALWAYS, 24, sizeof(((VkWriteDescriptorSet *)0)->dstSet) / 8, 0, 0},
    {offsetof(VkWriteDescriptorSet, pImageInfo), SHAPES, 0, WORD, WHEN_IMAGE, 39, sizeof(VkDescriptorImageInfo), offsetof(VkWriteDescriptorSet, descriptorCount), 0},
    {offsetof(VkWriteDescriptorSet, pBufferInfo), SHAPES, 0, WORD, WHEN_BUFFER, 40, sizeof(VkDescriptorBufferInfo), offsetof(VkWriteDescriptorSet, descriptorCount), 0},
    {offsetof(VkWriteDescriptorSet, pTexelBufferView), HANDLES, 0, WORD, WHEN_TEXEL, 16, sizeof(VkBufferView), offsetof(VkWriteDescriptorSet, descriptorCount), 0},
    {offsetof(VkCopyDescriptorSet, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyDescriptorSet, srcSet), HANDLE, 0, ONE, ALWAYS, 24, sizeof(((VkCopyDescriptorSet *)0)->srcSet) / 8, 0, 0},
    {offsetof(VkCopyDescriptorSet, dstSet), HANDLE, 0, ONE, ALWAYS, 24, sizeof(((VkCopyDescriptorSet *)0)->dstSet) / 8, 0, 0},
    {offsetof(VkPipelineVertexInputStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineVertexInputStateCreateInfo, pVertexBindingDescriptions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkVertexInputBindingDescription), offsetof(VkPipelineVertexInputStateCreateInfo, vertexBindingDescriptionCount), 0},
    {offsetof(VkPipelineVertexInputStateCreateInfo, pVertexAttributeDescriptions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkVertexInputAttributeDescription), offsetof(VkPipelineVertexInputStateCreateInfo, vertexAttributeDescriptionCount), 0},
    {offsetof(VkPipelineInputAssemblyStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineTessellationStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineViewportStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineViewportStateCreateInfo, pViewports), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkViewport), offsetof(VkPipelineViewportStateCreateInfo, viewportCount), 0},
    {offsetof(VkPipelineViewportStateCreateInfo, pScissors), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkRect2D), offsetof(VkPipelineViewportStateCreateInfo, scissorCount), 0},
    {offsetof(VkPipelineRasterizationStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineMultisampleStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineMultisampleStateCreateInfo, pSampleMask), PLAIN, 0, MASKS, ALWAYS, 0, sizeof(VkSampleMask), offsetof(VkPipelineMultisampleStateCreateInfo, rasterizationSamples), 0},
    {offsetof(VkPipelineDepthStencilStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineColorBlendStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineColorBlendStateCreateInfo, pAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkPipelineColorBlendAttachmentState), offsetof(VkPipelineColorBlendStateCreateInfo, attachmentCount), 0},
    {offsetof(VkPipelineDynamicStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineDynamicStateCreateInfo, pDynamicStates), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDynamicState), offsetof(VkPipelineDynamicStateCreateInfo, dynamicStateCount), 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pStages), SHAPES, 0, WORD, ALWAYS, 31, sizeof(VkPipelineShaderStageCreateInfo), offsetof(VkGraphicsPipelineCreateInfo, stageCount), 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pVertexInputState), SHAPES, 0, ONE, ALWAYS, 43, sizeof(VkPipelineVertexInputStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pInputAssemblyState), SHAPES, 0, ONE, ALWAYS, 44, sizeof(VkPipelineInputAssemblyStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pTessellationState), SHAPES, 0, ONE, WHEN_TESSELLATION, 45, sizeof(VkPipelineTessellationStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pViewportState), SHAPES, 0, ONE, WHEN_PIXELS, 46, sizeof(VkPipelineViewportStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pRasterizationState), SHAPES, 0, ONE, ALWAYS, 47, sizeof(VkPipelineRasterizationStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pMultisampleState), SHAPES, 0, ONE, WHEN_PIXELS, 48, sizeof(VkPipelineMultisampleStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pDepthStencilState), SHAPES, 0, ONE, WHEN_PIXELS, 49, sizeof(VkPipelineDepthStencilStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pColorBlendState), SHAPES, 0, ONE, WHEN_PIXELS, 50, sizeof(VkPipelineColorBlendStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, pDynamicState), SHAPES, 0, ONE, ALWAYS, 51, sizeof(VkPipelineDynamicStateCreateInfo), 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, layout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((VkGraphicsPipelineCreateInfo *)0)->layout) / 8, 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((VkGraphicsPipelineCreateInfo *)0)->renderPass) / 8, 0, 0},
    {offsetof(VkGraphicsPipelineCreateInfo, basePipelineHandle), HANDLE, 0, ONE, ALWAYS, 20, sizeof(((VkGraphicsPipelineCreateInfo *)0)->basePipelineHandle) / 8, 0, 0},
    {offsetof(VkFramebufferCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFramebufferCreateInfo, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((VkFramebufferCreateInfo *)0)->renderPass) / 8, 0, 0},
    {offsetof(VkFramebufferCreateInfo, pAttachments), HANDLES, 0, WORD, ALWAYS, 11, sizeof(VkImageView), offsetof(VkFramebufferCreateInfo, attachmentCount), 0},
    {offsetof(VkSubpassDescription, pInputAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkAttachmentReference), offsetof(VkSubpassDescription, inputAttachmentCount), 0},
    {offsetof(VkSubpassDescription, pColorAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkAttachmentReference), offsetof(VkSubpassDescription, colorAttachmentCount), 0},
    {offsetof(VkSubpassDescription, pResolveAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkAttachmentReference), offsetof(VkSubpassDescription, colorAttachmentCount), 0},
    {offsetof(VkSubpassDescription, pDepthStencilAttachment), PLAIN, 0, ONE, ALWAYS, 0, sizeof(VkAttachmentReference), 0, 0},
    {offsetof(VkSubpassDescription, pPreserveAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkSubpassDescription, preserveAttachmentCount), 0},
    {offsetof(VkRenderPassCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassCreateInfo, pAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkAttachmentDescription), offsetof(VkRenderPassCreateInfo, attachmentCount), 0},
    {offsetof(VkRenderPassCreateInfo, pSubpasses), SHAPES, 0, WORD, ALWAYS, 54, sizeof(VkSubpassDescription), offsetof(VkRenderPassCreateInfo, subpassCount), 0},
    {offsetof(VkRenderPassCreateInfo, pDependencies), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkSubpassDependency), offsetof(VkRenderPassCreateInfo, dependencyCount), 0},
    {offsetof(VkRenderPassBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassBeginInfo, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((VkRenderPassBeginInfo *)0)->renderPass) / 8, 0, 0},
    {offsetof(VkRenderPassBeginInfo, framebuffer), HANDLE, 0, ONE, ALWAYS, 14, sizeof(((VkRenderPassBeginInfo *)0)->framebuffer) / 8, 0, 0},
    {offsetof(VkRenderPassBeginInfo, pClearValues), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkClearValue), offsetof(VkRenderPassBeginInfo, clearValueCount), 0},
    {offsetof(VkBindBufferMemoryInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindBufferMemoryInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBindBufferMemoryInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkBindBufferMemoryInfo, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkBindBufferMemoryInfo *)0)->memory) / 8, 0, 0},
    {offsetof(VkBindImageMemoryInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindImageMemoryInfo, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkBindImageMemoryInfo *)0)->image) / 8, 0, 0},
    {offsetof(VkBindImageMemoryInfo, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkBindImageMemoryInfo *)0)->memory) / 8, 0, 0},
    {offsetof(VkPhysicalDeviceGroupProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceGroupProperties, physicalDevices), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((VkPhysicalDeviceGroupProperties *)0)->physicalDevices) / 8, 0, 0},
    {offsetof(VkImageMemoryRequirementsInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageMemoryRequirementsInfo2, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkImageMemoryRequirementsInfo2 *)0)->image) / 8, 0, 0},
    {offsetof(VkMemoryRequirements2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryRequirementsInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryRequirementsInfo2, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBufferMemoryRequirementsInfo2 *)0)->buffer) / 8, 0, 0},
    {offsetof(VkImageSparseMemoryRequirementsInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageSparseMemoryRequirementsInfo2, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkImageSparseMemoryRequirementsInfo2 *)0)->image) / 8, 0, 0},
    {offsetof(VkSparseImageMemoryRequirements2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceFeatures2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFormatProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceImageFormatInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageFormatProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkQueueFamilyProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMemoryProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSparseImageFormatInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSparseImageFormatProperties2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceQueueInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExternalBufferInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalBufferProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExternalFenceInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalFenceProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExternalSemaphoreInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalSemaphoreProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorUpdateTemplateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorUpdateTemplateCreateInfo, pDescriptorUpdateEntries), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDescriptorUpdateTemplateEntry), offsetof(VkDescriptorUpdateTemplateCreateInfo, descriptorUpdateEntryCount), 0},
    {offsetof(VkDescriptorUpdateTemplateCreateInfo, descriptorSetLayout), HANDLE, 0, ONE, ALWAYS, 21, sizeof(((VkDescriptorUpdateTemplateCreateInfo *)0)->descriptorSetLayout) / 8, 0, 0},
    {offsetof(VkDescriptorUpdateTemplateCreateInfo, pipelineLayout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((VkDescriptorUpdateTemplateCreateInfo *)0)->pipelineLayout) / 8, 0, 0},
    {offsetof(VkDescriptorSetLayoutSupport, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSamplerYcbcrConversionCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSemaphoreWaitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSemaphoreWaitInfo, pSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkSemaphoreWaitInfo, semaphoreCount), 0},
    {offsetof(VkSemaphoreWaitInfo, pValues), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint64_t), offsetof(VkSemaphoreWaitInfo, semaphoreCount), 0},
    {offsetof(VkSemaphoreSignalInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSemaphoreSignalInfo, semaphore), HANDLE, 0, ONE, ALWAYS, 4, sizeof(((VkSemaphoreSignalInfo *)0)->semaphore) / 8, 0, 0},
    {offsetof(VkBufferDeviceAddressInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferDeviceAddressInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBufferDeviceAddressInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkDeviceMemoryOpaqueCaptureAddressInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceMemoryOpaqueCaptureAddressInfo, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((VkDeviceMemoryOpaqueCaptureAddressInfo *)0)->memory) / 8, 0, 0},
    {offsetof(VkAttachmentDescription2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkAttachmentReference2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubpassDescription2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubpassDescription2, pInputAttachments), SHAPES, 0, WORD, ALWAYS, 89, sizeof(VkAttachmentReference2), offsetof(VkSubpassDescription2, inputAttachmentCount), 0},
    {offsetof(VkSubpassDescription2, pColorAttachments), SHAPES, 0, WORD, ALWAYS, 89, sizeof(VkAttachmentReference2), offsetof(VkSubpassDescription2, colorAttachmentCount), 0},
    {offsetof(VkSubpassDescription2, pResolveAttachments), SHAPES, 0, WORD, ALWAYS, 89, sizeof(VkAttachmentReference2), offsetof(VkSubpassDescription2, colorAttachmentCount), 0},
    {offsetof(VkSubpassDescription2, pDepthStencilAttachment), SHAPES, 0, ONE, ALWAYS, 89, sizeof(VkAttachmentReference2), 0, 0},
    {offsetof(VkSubpassDescription2, pPreserveAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkSubpassDescription2, preserveAttachmentCount), 0},
    {offsetof(VkSubpassDependency2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassCreateInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassCreateInfo2, pAttachments), SHAPES, 0, WORD, ALWAYS, 88, sizeof(VkAttachmentDescription2), offsetof(VkRenderPassCreateInfo2, attachmentCount), 0},
    {offsetof(VkRenderPassCreateInfo2, pSubpasses), SHAPES, 0, WORD, ALWAYS, 90, sizeof(VkSubpassDescription2), offsetof(VkRenderPassCreateInfo2, subpassCount), 0},
    {offsetof(VkRenderPassCreateInfo2, pDependencies), SHAPES, 0, WORD, ALWAYS, 91, sizeof(VkSubpassDependency2), offsetof(VkRenderPassCreateInfo2, dependencyCount), 0},
    {offsetof(VkRenderPassCreateInfo2, pCorrelatedViewMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkRenderPassCreateInfo2, correlatedViewMaskCount), 0},
    {offsetof(VkSubpassBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubpassEndInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceToolProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPrivateDataSlotCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryBarrier2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryBarrier2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferMemoryBarrier2, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkBufferMemoryBarrier2 *)0)->buffer) / 8, 0, 0},
    {offsetof(VkImageMemoryBarrier2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageMemoryBarrier2, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkImageMemoryBarrier2 *)0)->image) / 8, 0, 0},
    {offsetof(VkDependencyInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDependencyInfo, pMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 97, sizeof(VkMemoryBarrier2), offsetof(VkDependencyInfo, memoryBarrierCount), 0},
    {offsetof(VkDependencyInfo, pBufferMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 98, sizeof(VkBufferMemoryBarrier2), offsetof(VkDependencyInfo, bufferMemoryBarrierCount), 0},
    {offsetof(VkDependencyInfo, pImageMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 99, sizeof(VkImageMemoryBarrier2), offsetof(VkDependencyInfo, imageMemoryBarrierCount), 0},
    {offsetof(VkSemaphoreSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSemaphoreSubmitInfo, semaphore), HANDLE, 0, ONE, ALWAYS, 4, sizeof(((VkSemaphoreSubmitInfo *)0)->semaphore) / 8, 0, 0},
    {offsetof(VkCommandBufferSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferSubmitInfo, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((VkCommandBufferSubmitInfo *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(VkSubmitInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubmitInfo2, pWaitSemaphoreInfos), SHAPES, 0, WORD, ALWAYS, 101, sizeof(VkSemaphoreSubmitInfo), offsetof(VkSubmitInfo2, waitSemaphoreInfoCount), 0},
    {offsetof(VkSubmitInfo2, pCommandBufferInfos), SHAPES, 0, WORD, ALWAYS, 102, sizeof(VkCommandBufferSubmitInfo), offsetof(VkSubmitInfo2, commandBufferInfoCount), 0},
    {offsetof(VkSubmitInfo2, pSignalSemaphoreInfos), SHAPES, 0, WORD, ALWAYS, 101, sizeof(VkSemaphoreSubmitInfo), offsetof(VkSubmitInfo2, signalSemaphoreInfoCount), 0},
    {offsetof(VkBufferCopy2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyBufferInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyBufferInfo2, srcBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkCopyBufferInfo2 *)0)->srcBuffer) / 8, 0, 0},
    {offsetof(VkCopyBufferInfo2, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkCopyBufferInfo2 *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(VkCopyBufferInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 104, sizeof(VkBufferCopy2), offsetof(VkCopyBufferInfo2, regionCount), 0},
    {offsetof(VkImageCopy2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyImageInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyImageInfo2, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkCopyImageInfo2 *)0)->srcImage) / 8, 0, 0},
    {offsetof(VkCopyImageInfo2, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkCopyImageInfo2 *)0)->dstImage) / 8, 0, 0},
    {offsetof(VkCopyImageInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 106, sizeof(VkImageCopy2), offsetof(VkCopyImageInfo2, regionCount), 0},
    {offsetof(VkBufferImageCopy2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyBufferToImageInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyBufferToImageInfo2, srcBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkCopyBufferToImageInfo2 *)0)->srcBuffer) / 8, 0, 0},
    {offsetof(VkCopyBufferToImageInfo2, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkCopyBufferToImageInfo2 *)0)->dstImage) / 8, 0, 0},
    {offsetof(VkCopyBufferToImageInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 108, sizeof(VkBufferImageCopy2), offsetof(VkCopyBufferToImageInfo2, regionCount), 0},
    {offsetof(VkCopyImageToBufferInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCopyImageToBufferInfo2, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkCopyImageToBufferInfo2 *)0)->srcImage) / 8, 0, 0},
    {offsetof(VkCopyImageToBufferInfo2, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkCopyImageToBufferInfo2 *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(VkCopyImageToBufferInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 108, sizeof(VkBufferImageCopy2), offsetof(VkCopyImageToBufferInfo2, regionCount), 0},
    {offsetof(VkDeviceBufferMemoryRequirements, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceBufferMemoryRequirements, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 16, sizeof(VkBufferCreateInfo), 0, 0},
    {offsetof(VkDeviceImageMemoryRequirements, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceImageMemoryRequirements, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 17, sizeof(VkImageCreateInfo), 0, 0},
    {offsetof(VkImageBlit2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBlitImageInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBlitImageInfo2, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkBlitImageInfo2 *)0)->srcImage) / 8, 0, 0},
    {offsetof(VkBlitImageInfo2, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkBlitImageInfo2 *)0)->dstImage) / 8, 0, 0},
    {offsetof(VkBlitImageInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 113, sizeof(VkImageBlit2), offsetof(VkBlitImageInfo2, regionCount), 0},
    {offsetof(VkImageResolve2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkResolveImageInfo2, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkResolveImageInfo2, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkResolveImageInfo2 *)0)->srcImage) / 8, 0, 0},
    {offsetof(VkResolveImageInfo2, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkResolveImageInfo2 *)0)->dstImage) / 8, 0, 0},
    {offsetof(VkResolveImageInfo2, pRegions), SHAPES, 0, WORD, ALWAYS, 115, sizeof(VkImageResolve2), offsetof(VkResolveImageInfo2, regionCount), 0},
    {offsetof(VkRenderingAttachmentInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderingAttachmentInfo, imageView), HANDLE, 0, ONE, ALWAYS, 11, sizeof(((VkRenderingAttachmentInfo *)0)->imageView) / 8, 0, 0},
    {offsetof(VkRenderingAttachmentInfo, resolveImageView), HANDLE, 0, ONE, ALWAYS, 11, sizeof(((VkRenderingAttachmentInfo *)0)->resolveImageView) / 8, 0, 0},
    {offsetof(VkRenderingInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderingInfo, pColorAttachments), SHAPES, 0, WORD, ALWAYS, 117, sizeof(VkRenderingAttachmentInfo), offsetof(VkRenderingInfo, colorAttachmentCount), 0},
    {offsetof(VkRenderingInfo, pDepthAttachment), SHAPES, 0, ONE, ALWAYS, 117, sizeof(VkRenderingAttachmentInfo), 0, 0},
    {offsetof(VkRenderingInfo, pStencilAttachment), SHAPES, 0, ONE, ALWAYS, 117, sizeof(VkRenderingAttachmentInfo), 0, 0},
    {offsetof(VkSampleLocationsInfoEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSampleLocationsInfoEXT, pSampleLocations), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkSampleLocationEXT), offsetof(VkSampleLocationsInfoEXT, sampleLocationsCount), 0},
    {offsetof(VkMultisamplePropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryHostPointerPropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkAcquireNextImageInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkAcquireNextImageInfoKHR, swapchain), HANDLE, 0, ONE, ALWAYS, 28, sizeof(((VkAcquireNextImageInfoKHR *)0)->swapchain) / 8, 0, 0},
    {offsetof(VkAcquireNextImageInfoKHR, semaphore), HANDLE, 0, ONE, ALWAYS, 4, sizeof(((VkAcquireNextImageInfoKHR *)0)->semaphore) / 8, 0, 0},
    {offsetof(VkAcquireNextImageInfoKHR, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((VkAcquireNextImageInfoKHR *)0)->fence) / 8, 0, 0},
    {offsetof(VkAttachmentDescriptionStencilLayout, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkAttachmentReferenceStencilLayout, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkAttachmentSampleLocationsEXT, sampleLocationsInfo), INSIDE, 0, ONE, ALWAYS, 119, sizeof(((VkAttachmentSampleLocationsEXT *)0)->sampleLocationsInfo) / sizeof(VkSampleLocationsInfoEXT), 0, 0},
    {offsetof(VkBaseInStructure, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBaseOutStructure, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindBufferMemoryDeviceGroupInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindBufferMemoryDeviceGroupInfo, pDeviceIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkBindBufferMemoryDeviceGroupInfo, deviceIndexCount), 0},
    {offsetof(VkBindImageMemoryDeviceGroupInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindImageMemoryDeviceGroupInfo, pDeviceIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkBindImageMemoryDeviceGroupInfo, deviceIndexCount), 0},
    {offsetof(VkBindImageMemoryDeviceGroupInfo, pSplitInstanceBindRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkRect2D), offsetof(VkBindImageMemoryDeviceGroupInfo, splitInstanceBindRegionCount), 0},
    {offsetof(VkBindImageMemorySwapchainInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBindImageMemorySwapchainInfoKHR, swapchain), HANDLE, 0, ONE, ALWAYS, 28, sizeof(((VkBindImageMemorySwapchainInfoKHR *)0)->swapchain) / 8, 0, 0},
    {offsetof(VkBindImagePlaneMemoryInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkBufferOpaqueCaptureAddressCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferInheritanceRenderingInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkCommandBufferInheritanceRenderingInfo, pColorAttachmentFormats), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkFormat), offsetof(VkCommandBufferInheritanceRenderingInfo, colorAttachmentCount), 0},
    {offsetof(VkDescriptorPoolInlineUniformBlockCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetLayoutBindingFlagsCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetLayoutBindingFlagsCreateInfo, pBindingFlags), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDescriptorBindingFlags), offsetof(VkDescriptorSetLayoutBindingFlagsCreateInfo, bindingCount), 0},
    {offsetof(VkDescriptorSetVariableDescriptorCountAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDescriptorSetVariableDescriptorCountAllocateInfo, pDescriptorCounts), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkDescriptorSetVariableDescriptorCountAllocateInfo, descriptorSetCount), 0},
    {offsetof(VkDescriptorSetVariableDescriptorCountLayoutSupport, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupBindSparseInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupCommandBufferBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupDeviceCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupDeviceCreateInfo, pPhysicalDevices), HANDLES, 0, WORD, ALWAYS, 1, sizeof(VkPhysicalDevice), offsetof(VkDeviceGroupDeviceCreateInfo, physicalDeviceCount), 0},
    {offsetof(VkDeviceGroupPresentCapabilitiesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupPresentInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupPresentInfoKHR, pDeviceMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkDeviceGroupPresentInfoKHR, swapchainCount), 0},
    {offsetof(VkDeviceGroupRenderPassBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupRenderPassBeginInfo, pDeviceRenderAreas), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkRect2D), offsetof(VkDeviceGroupRenderPassBeginInfo, deviceRenderAreaCount), 0},
    {offsetof(VkDeviceGroupSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDeviceGroupSubmitInfo, pWaitSemaphoreDeviceIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkDeviceGroupSubmitInfo, waitSemaphoreCount), 0},
    {offsetof(VkDeviceGroupSubmitInfo, pCommandBufferDeviceMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkDeviceGroupSubmitInfo, commandBufferCount), 0},
    {offsetof(VkDeviceGroupSubmitInfo, pSignalSemaphoreDeviceIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkDeviceGroupSubmitInfo, signalSemaphoreCount), 0},
    {offsetof(VkDeviceGroupSwapchainCreateInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkDevicePrivateDataCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExportFenceCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExportMemoryAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExportSemaphoreCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalImageFormatProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalMemoryBufferCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkExternalMemoryImageCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFormatProperties3, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFramebufferAttachmentImageInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFramebufferAttachmentImageInfo, pViewFormats), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkFormat), offsetof(VkFramebufferAttachmentImageInfo, viewFormatCount), 0},
    {offsetof(VkFramebufferAttachmentsCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkFramebufferAttachmentsCreateInfo, pAttachmentImageInfos), SHAPES, 0, WORD, ALWAYS, 154, sizeof(VkFramebufferAttachmentImageInfo), offsetof(VkFramebufferAttachmentsCreateInfo, attachmentImageInfoCount), 0},
    {offsetof(VkImageFormatListCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageFormatListCreateInfo, pViewFormats), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkFormat), offsetof(VkImageFormatListCreateInfo, viewFormatCount), 0},
    {offsetof(VkImagePlaneMemoryRequirementsInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageStencilUsageCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageSwapchainCreateInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImageSwapchainCreateInfoKHR, swapchain), HANDLE, 0, ONE, ALWAYS, 28, sizeof(((VkImageSwapchainCreateInfoKHR *)0)->swapchain) / 8, 0, 0},
    {offsetof(VkImageViewUsageCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImportMemoryHostPointerInfoEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkImportMemoryHostPointerInfoEXT, pHostPointer), DROP, 1, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryAllocateFlagsInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryDedicatedAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryDedicatedAllocateInfo, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((VkMemoryDedicatedAllocateInfo *)0)->image) / 8, 0, 0},
    {offsetof(VkMemoryDedicatedAllocateInfo, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((VkMemoryDedicatedAllocateInfo *)0)->buffer) / 8, 0, 0},
    {offsetof(VkMemoryDedicatedRequirements, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkMemoryOpaqueCaptureAddressAllocateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevice16BitStorageFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevice8BitStorageFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceBufferDeviceAddressFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDepthClipControlFeaturesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDepthStencilResolveProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDescriptorIndexingFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDescriptorIndexingProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDriverProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceDynamicRenderingFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExtendedDynamicState3FeaturesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExtendedDynamicState3PropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExternalImageFormatInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceExternalMemoryHostPropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceFloatControlsProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceFragmentShaderBarycentricFeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceHostQueryResetFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceIDProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceImage2DViewOf3DFeaturesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceImageRobustnessFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceImagelessFramebufferFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceIndexTypeUint8Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceInlineUniformBlockFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceInlineUniformBlockProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceLineRasterizationFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceLineRasterizationProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMaintenance3Properties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMaintenance4Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMaintenance4Properties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMemoryBudgetPropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMultiviewFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceMultiviewProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevicePipelineCreationCacheControlFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevicePointClippingProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevicePortabilitySubsetFeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevicePortabilitySubsetPropertiesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDevicePrivateDataFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceProtectedMemoryFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceProtectedMemoryProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceRobustness2FeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceRobustness2PropertiesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSampleLocationsPropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSamplerFilterMinmaxProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSamplerYcbcrConversionFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceScalarBlockLayoutFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSeparateDepthStencilLayoutsFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderAtomicFloatFeaturesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderAtomicInt64Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderDemoteToHelperInvocationFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderDrawParametersFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderExpectAssumeFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderFloat16Int8Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderFloatControls2Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderIntegerDotProductFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderIntegerDotProductProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderMaximalReconvergenceFeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderRelaxedExtendedInstructionFeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderSubgroupExtendedTypesFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderSubgroupRotateFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderSubgroupUniformControlFlowFeaturesKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceShaderTerminateInvocationFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSubgroupProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSubgroupSizeControlFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSubgroupSizeControlProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSurfaceInfo2KHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceSurfaceInfo2KHR, surface), HANDLE, 0, ONE, ALWAYS, 29, sizeof(((VkPhysicalDeviceSurfaceInfo2KHR *)0)->surface) / 8, 0, 0},
    {offsetof(VkPhysicalDeviceSynchronization2Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceTexelBufferAlignmentProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceTextureCompressionASTCHDRFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceTimelineSemaphoreFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceTimelineSemaphoreProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceUniformBufferStandardLayoutFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVariablePointersFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVertexAttributeDivisorFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVertexAttributeDivisorPropertiesEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVertexAttributeDivisorProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan11Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan11Properties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan12Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan12Properties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan13Features, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkan13Properties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceVulkanMemoryModelFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineCreationFeedbackCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineCreationFeedbackCreateInfo, pPipelineCreationFeedback), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkPipelineCreationFeedback), 0, 0},
    {offsetof(VkPipelineCreationFeedbackCreateInfo, pPipelineStageCreationFeedbacks), PLAIN, 1, WORD, ALWAYS, 0, sizeof(VkPipelineCreationFeedback), offsetof(VkPipelineCreationFeedbackCreateInfo, pipelineStageCreationFeedbackCount), 0},
    {offsetof(VkPipelineRasterizationLineStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineRenderingCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineRenderingCreateInfo, pColorAttachmentFormats), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkFormat), offsetof(VkPipelineRenderingCreateInfo, colorAttachmentCount), 0},
    {offsetof(VkPipelineSampleLocationsStateCreateInfoEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineSampleLocationsStateCreateInfoEXT, sampleLocationsInfo), INSIDE, 0, ONE, ALWAYS, 119, sizeof(((VkPipelineSampleLocationsStateCreateInfoEXT *)0)->sampleLocationsInfo) / sizeof(VkSampleLocationsInfoEXT), 0, 0},
    {offsetof(VkPipelineShaderStageRequiredSubgroupSizeCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineTessellationDomainOriginStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineVertexInputDivisorStateCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPipelineVertexInputDivisorStateCreateInfo, pVertexBindingDivisors), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkVertexInputBindingDivisorDescription), offsetof(VkPipelineVertexInputDivisorStateCreateInfo, vertexBindingDivisorCount), 0},
    {offsetof(VkPipelineViewportDepthClipControlCreateInfoEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPresentInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkPresentInfoKHR, pWaitSemaphores), HANDLES, 0, WORD, ALWAYS, 4, sizeof(VkSemaphore), offsetof(VkPresentInfoKHR, waitSemaphoreCount), 0},
    {offsetof(VkPresentInfoKHR, pSwapchains), HANDLES, 0, WORD, ALWAYS, 28, sizeof(VkSwapchainKHR), offsetof(VkPresentInfoKHR, swapchainCount), 0},
    {offsetof(VkPresentInfoKHR, pImageIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkPresentInfoKHR, swapchainCount), 0},
    {offsetof(VkPresentInfoKHR, pResults), PLAIN, 1, WORD, ALWAYS, 0, sizeof(VkResult), offsetof(VkPresentInfoKHR, swapchainCount), 0},
    {offsetof(VkProtectedSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassAttachmentBeginInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassAttachmentBeginInfo, pAttachments), HANDLES, 0, WORD, ALWAYS, 11, sizeof(VkImageView), offsetof(VkRenderPassAttachmentBeginInfo, attachmentCount), 0},
    {offsetof(VkRenderPassInputAttachmentAspectCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassInputAttachmentAspectCreateInfo, pAspectReferences), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkInputAttachmentAspectReference), offsetof(VkRenderPassInputAttachmentAspectCreateInfo, aspectReferenceCount), 0},
    {offsetof(VkRenderPassMultiviewCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassMultiviewCreateInfo, pViewMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkRenderPassMultiviewCreateInfo, subpassCount), 0},
    {offsetof(VkRenderPassMultiviewCreateInfo, pViewOffsets), PLAIN, 0, WORD, ALWAYS, 0, sizeof(int32_t), offsetof(VkRenderPassMultiviewCreateInfo, dependencyCount), 0},
    {offsetof(VkRenderPassMultiviewCreateInfo, pCorrelationMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkRenderPassMultiviewCreateInfo, correlationMaskCount), 0},
    {offsetof(VkSubpassSampleLocationsEXT, sampleLocationsInfo), INSIDE, 0, ONE, ALWAYS, 119, sizeof(((VkSubpassSampleLocationsEXT *)0)->sampleLocationsInfo) / sizeof(VkSampleLocationsInfoEXT), 0, 0},
    {offsetof(VkRenderPassSampleLocationsBeginInfoEXT, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkRenderPassSampleLocationsBeginInfoEXT, pAttachmentInitialSampleLocations), SHAPES, 0, WORD, ALWAYS, 125, sizeof(VkAttachmentSampleLocationsEXT), offsetof(VkRenderPassSampleLocationsBeginInfoEXT, attachmentInitialSampleLocationsCount), 0},
    {offsetof(VkRenderPassSampleLocationsBeginInfoEXT, pPostSubpassSampleLocations), SHAPES, 0, WORD, ALWAYS, 262, sizeof(VkSubpassSampleLocationsEXT), offsetof(VkRenderPassSampleLocationsBeginInfoEXT, postSubpassSampleLocationsCount), 0},
    {offsetof(VkSamplerReductionModeCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSamplerYcbcrConversionImageFormatProperties, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSamplerYcbcrConversionInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSamplerYcbcrConversionInfo, conversion), HANDLE, 0, ONE, ALWAYS, 26, sizeof(((VkSamplerYcbcrConversionInfo *)0)->conversion) / 8, 0, 0},
    {offsetof(VkSemaphoreTypeCreateInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubpassDescriptionDepthStencilResolve, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSubpassDescriptionDepthStencilResolve, pDepthStencilResolveAttachment), SHAPES, 0, ONE, ALWAYS, 89, sizeof(VkAttachmentReference2), 0, 0},
    {offsetof(VkSurfaceCapabilities2KHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSurfaceFormat2KHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSwapchainCreateInfoKHR, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkSwapchainCreateInfoKHR, surface), HANDLE, 0, ONE, ALWAYS, 29, sizeof(((VkSwapchainCreateInfoKHR *)0)->surface) / 8, 0, 0},
    {offsetof(VkSwapchainCreateInfoKHR, pQueueFamilyIndices), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(VkSwapchainCreateInfoKHR, queueFamilyIndexCount), 0},
    {offsetof(VkSwapchainCreateInfoKHR, oldSwapchain), HANDLE, 0, ONE, ALWAYS, 28, sizeof(((VkSwapchainCreateInfoKHR *)0)->oldSwapchain) / 8, 0, 0},
    {offsetof(VkTimelineSemaphoreSubmitInfo, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkTimelineSemaphoreSubmitInfo, pWaitSemaphoreValues), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint64_t), offsetof(VkTimelineSemaphoreSubmitInfo, waitSemaphoreValueCount), 0},
    {offsetof(VkTimelineSemaphoreSubmitInfo, pSignalSemaphoreValues), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint64_t), offsetof(VkTimelineSemaphoreSubmitInfo, signalSemaphoreValueCount), 0},
    {offsetof(VkWriteDescriptorSetInlineUniformBlock, pNext), CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(VkWriteDescriptorSetInlineUniformBlock, pData), PLAIN, 0, WORD, ALWAYS, 0, 1, offsetof(VkWriteDescriptorSetInlineUniformBlock, dataSize), 0},
    {offsetof(args_vkCreateInstance, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 1, sizeof(VkInstanceCreateInfo), 0, 0},
    {offsetof(args_vkCreateInstance, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateInstance, pInstance), HANDLES, 1, ONE, ALWAYS, 0, sizeof(VkInstance), 0, 0},
    {offsetof(args_vkDestroyInstance, instance), HANDLE, 0, ONE, ALWAYS, 0, sizeof(((args_vkDestroyInstance *)0)->instance) / 8, 0, 0},
    {offsetof(args_vkDestroyInstance, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkEnumeratePhysicalDevices, instance), HANDLE, 0, ONE, ALWAYS, 0, sizeof(((args_vkEnumeratePhysicalDevices *)0)->instance) / 8, 0, 0},
    {offsetof(args_vkEnumeratePhysicalDevices, pPhysicalDeviceCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumeratePhysicalDevices, pPhysicalDevices), HANDLES, 1, WORD_AT, ALWAYS, 1, sizeof(VkPhysicalDevice), offsetof(args_vkEnumeratePhysicalDevices, pPhysicalDeviceCount), 0},
    {offsetof(args_vkGetPhysicalDeviceFeatures, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceFeatures *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFeatures, pFeatures), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkPhysicalDeviceFeatures), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFormatProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceFormatProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFormatProperties, pFormatProperties), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkFormatProperties), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceImageFormatProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceImageFormatProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceImageFormatProperties, pImageFormatProperties), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkImageFormatProperties), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceProperties, pProperties), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkPhysicalDeviceProperties), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceQueueFamilyProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties, pQueueFamilyPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties, pQueueFamilyProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkQueueFamilyProperties), offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties, pQueueFamilyPropertyCount), 0},
    {offsetof(args_vkGetPhysicalDeviceMemoryProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceMemoryProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceMemoryProperties, pMemoryProperties), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkPhysicalDeviceMemoryProperties), 0, 0},
    {offsetof(args_vkGetInstanceProcAddr, instance), HANDLE, 0, ONE, ALWAYS, 0, sizeof(((args_vkGetInstanceProcAddr *)0)->instance) / 8, 0, 0},
    {offsetof(args_vkGetInstanceProcAddr, pName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(args_vkGetDeviceProcAddr, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceProcAddr *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceProcAddr, pName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(args_vkCreateDevice, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkCreateDevice *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkCreateDevice, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 3, sizeof(VkDeviceCreateInfo), 0, 0},
    {offsetof(args_vkCreateDevice, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDevice, pDevice), HANDLES, 1, ONE, ALWAYS, 2, sizeof(VkDevice), 0, 0},
    {offsetof(args_vkDestroyDevice, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyDevice *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyDevice, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkEnumerateInstanceExtensionProperties, pLayerName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(args_vkEnumerateInstanceExtensionProperties, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumerateInstanceExtensionProperties, pProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkExtensionProperties), offsetof(args_vkEnumerateInstanceExtensionProperties, pPropertyCount), 0},
    {offsetof(args_vkEnumerateDeviceExtensionProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkEnumerateDeviceExtensionProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkEnumerateDeviceExtensionProperties, pLayerName), TEXT, 0, ONE, ALWAYS, 0, sizeof(char), 0, 0},
    {offsetof(args_vkEnumerateDeviceExtensionProperties, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumerateDeviceExtensionProperties, pProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkExtensionProperties), offsetof(args_vkEnumerateDeviceExtensionProperties, pPropertyCount), 0},
    {offsetof(args_vkEnumerateInstanceLayerProperties, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumerateInstanceLayerProperties, pProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkLayerProperties), offsetof(args_vkEnumerateInstanceLayerProperties, pPropertyCount), 0},
    {offsetof(args_vkEnumerateDeviceLayerProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkEnumerateDeviceLayerProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkEnumerateDeviceLayerProperties, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumerateDeviceLayerProperties, pProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkLayerProperties), offsetof(args_vkEnumerateDeviceLayerProperties, pPropertyCount), 0},
    {offsetof(args_vkGetDeviceQueue, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceQueue *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceQueue, pQueue), HANDLES, 1, ONE, ALWAYS, 3, sizeof(VkQueue), 0, 0},
    {offsetof(args_vkQueueSubmit, queue), HANDLE, 0, ONE, ALWAYS, 3, sizeof(((args_vkQueueSubmit *)0)->queue) / 8, 0, 0},
    {offsetof(args_vkQueueSubmit, pSubmits), SHAPES, 0, WORD, ALWAYS, 4, sizeof(VkSubmitInfo), offsetof(args_vkQueueSubmit, submitCount), 0},
    {offsetof(args_vkQueueSubmit, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((args_vkQueueSubmit *)0)->fence) / 8, 0, 0},
    {offsetof(args_vkQueueWaitIdle, queue), HANDLE, 0, ONE, ALWAYS, 3, sizeof(((args_vkQueueWaitIdle *)0)->queue) / 8, 0, 0},
    {offsetof(args_vkDeviceWaitIdle, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDeviceWaitIdle *)0)->device) / 8, 0, 0},
    {offsetof(args_vkAllocateMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkAllocateMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkAllocateMemory, pAllocateInfo), SHAPES, 0, ONE, ALWAYS, 5, sizeof(VkMemoryAllocateInfo), 0, 0},
    {offsetof(args_vkAllocateMemory, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkAllocateMemory, pMemory), HANDLES, 1, ONE, ALWAYS, 7, sizeof(VkDeviceMemory), 0, 0},
    {offsetof(args_vkFreeMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkFreeMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkFreeMemory, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkFreeMemory *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkFreeMemory, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkMapMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkMapMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkMapMemory, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkMapMemory *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkMapMemory, ppData), DROP, 1, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkUnmapMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkUnmapMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkUnmapMemory, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkUnmapMemory *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkFlushMappedMemoryRanges, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkFlushMappedMemoryRanges *)0)->device) / 8, 0, 0},
    {offsetof(args_vkFlushMappedMemoryRanges, pMemoryRanges), SHAPES, 0, WORD, ALWAYS, 6, sizeof(VkMappedMemoryRange), offsetof(args_vkFlushMappedMemoryRanges, memoryRangeCount), 0},
    {offsetof(args_vkInvalidateMappedMemoryRanges, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkInvalidateMappedMemoryRanges *)0)->device) / 8, 0, 0},
    {offsetof(args_vkInvalidateMappedMemoryRanges, pMemoryRanges), SHAPES, 0, WORD, ALWAYS, 6, sizeof(VkMappedMemoryRange), offsetof(args_vkInvalidateMappedMemoryRanges, memoryRangeCount), 0},
    {offsetof(args_vkGetDeviceMemoryCommitment, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceMemoryCommitment *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceMemoryCommitment, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkGetDeviceMemoryCommitment *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkGetDeviceMemoryCommitment, pCommittedMemoryInBytes), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkDeviceSize), 0, 0},
    {offsetof(args_vkBindBufferMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkBindBufferMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkBindBufferMemory, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkBindBufferMemory *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkBindBufferMemory, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkBindBufferMemory *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkBindImageMemory, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkBindImageMemory *)0)->device) / 8, 0, 0},
    {offsetof(args_vkBindImageMemory, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkBindImageMemory *)0)->image) / 8, 0, 0},
    {offsetof(args_vkBindImageMemory, memory), HANDLE, 0, ONE, ALWAYS, 7, sizeof(((args_vkBindImageMemory *)0)->memory) / 8, 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetBufferMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkGetBufferMemoryRequirements *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements, pMemoryRequirements), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkMemoryRequirements), 0, 0},
    {offsetof(args_vkGetImageMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetImageMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetImageMemoryRequirements, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkGetImageMemoryRequirements *)0)->image) / 8, 0, 0},
    {offsetof(args_vkGetImageMemoryRequirements, pMemoryRequirements), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkMemoryRequirements), 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetImageSparseMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkGetImageSparseMemoryRequirements *)0)->image) / 8, 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements, pSparseMemoryRequirementCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements, pSparseMemoryRequirements), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkSparseImageMemoryRequirements), offsetof(args_vkGetImageSparseMemoryRequirements, pSparseMemoryRequirementCount), 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceSparseImageFormatProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties, pProperties), PLAIN, 1, WORD_AT, ALWAYS, 0, sizeof(VkSparseImageFormatProperties), offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties, pPropertyCount), 0},
    {offsetof(args_vkQueueBindSparse, queue), HANDLE, 0, ONE, ALWAYS, 3, sizeof(((args_vkQueueBindSparse *)0)->queue) / 8, 0, 0},
    {offsetof(args_vkQueueBindSparse, pBindInfo), SHAPES, 0, WORD, ALWAYS, 12, sizeof(VkBindSparseInfo), offsetof(args_vkQueueBindSparse, bindInfoCount), 0},
    {offsetof(args_vkQueueBindSparse, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((args_vkQueueBindSparse *)0)->fence) / 8, 0, 0},
    {offsetof(args_vkCreateFence, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateFence *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateFence, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 13, sizeof(VkFenceCreateInfo), 0, 0},
    {offsetof(args_vkCreateFence, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateFence, pFence), HANDLES, 1, ONE, ALWAYS, 6, sizeof(VkFence), 0, 0},
    {offsetof(args_vkDestroyFence, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyFence *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyFence, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((args_vkDestroyFence *)0)->fence) / 8, 0, 0},
    {offsetof(args_vkDestroyFence, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkResetFences, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkResetFences *)0)->device) / 8, 0, 0},
    {offsetof(args_vkResetFences, pFences), HANDLES, 0, WORD, ALWAYS, 6, sizeof(VkFence), offsetof(args_vkResetFences, fenceCount), 0},
    {offsetof(args_vkGetFenceStatus, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetFenceStatus *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetFenceStatus, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((args_vkGetFenceStatus *)0)->fence) / 8, 0, 0},
    {offsetof(args_vkWaitForFences, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkWaitForFences *)0)->device) / 8, 0, 0},
    {offsetof(args_vkWaitForFences, pFences), HANDLES, 0, WORD, ALWAYS, 6, sizeof(VkFence), offsetof(args_vkWaitForFences, fenceCount), 0},
    {offsetof(args_vkCreateSemaphore, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateSemaphore *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateSemaphore, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 14, sizeof(VkSemaphoreCreateInfo), 0, 0},
    {offsetof(args_vkCreateSemaphore, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateSemaphore, pSemaphore), HANDLES, 1, ONE, ALWAYS, 4, sizeof(VkSemaphore), 0, 0},
    {offsetof(args_vkDestroySemaphore, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroySemaphore *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroySemaphore, semaphore), HANDLE, 0, ONE, ALWAYS, 4, sizeof(((args_vkDestroySemaphore *)0)->semaphore) / 8, 0, 0},
    {offsetof(args_vkDestroySemaphore, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateQueryPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateQueryPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateQueryPool, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 15, sizeof(VkQueryPoolCreateInfo), 0, 0},
    {offsetof(args_vkCreateQueryPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateQueryPool, pQueryPool), HANDLES, 1, ONE, ALWAYS, 10, sizeof(VkQueryPool), 0, 0},
    {offsetof(args_vkDestroyQueryPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyQueryPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyQueryPool, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkDestroyQueryPool *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkDestroyQueryPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetQueryPoolResults, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetQueryPoolResults *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetQueryPoolResults, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkGetQueryPoolResults *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkGetQueryPoolResults, pData), PLAIN, 1, LONG, ALWAYS, 0, 1, offsetof(args_vkGetQueryPoolResults, dataSize), 0},
    {offsetof(args_vkCreateBuffer, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateBuffer *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateBuffer, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 16, sizeof(VkBufferCreateInfo), 0, 0},
    {offsetof(args_vkCreateBuffer, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateBuffer, pBuffer), HANDLES, 1, ONE, ALWAYS, 8, sizeof(VkBuffer), 0, 0},
    {offsetof(args_vkDestroyBuffer, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyBuffer *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyBuffer, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkDestroyBuffer *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkDestroyBuffer, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateImage, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateImage *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateImage, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 17, sizeof(VkImageCreateInfo), 0, 0},
    {offsetof(args_vkCreateImage, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateImage, pImage), HANDLES, 1, ONE, ALWAYS, 9, sizeof(VkImage), 0, 0},
    {offsetof(args_vkDestroyImage, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyImage *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyImage, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkDestroyImage *)0)->image) / 8, 0, 0},
    {offsetof(args_vkDestroyImage, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetImageSubresourceLayout, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetImageSubresourceLayout *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetImageSubresourceLayout, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkGetImageSubresourceLayout *)0)->image) / 8, 0, 0},
    {offsetof(args_vkGetImageSubresourceLayout, pSubresource), PLAIN, 0, ONE, ALWAYS, 0, sizeof(VkImageSubresource), 0, 0},
    {offsetof(args_vkGetImageSubresourceLayout, pLayout), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkSubresourceLayout), 0, 0},
    {offsetof(args_vkCreateImageView, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateImageView *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateImageView, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 18, sizeof(VkImageViewCreateInfo), 0, 0},
    {offsetof(args_vkCreateImageView, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateImageView, pView), HANDLES, 1, ONE, ALWAYS, 11, sizeof(VkImageView), 0, 0},
    {offsetof(args_vkDestroyImageView, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyImageView *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyImageView, imageView), HANDLE, 0, ONE, ALWAYS, 11, sizeof(((args_vkDestroyImageView *)0)->imageView) / 8, 0, 0},
    {offsetof(args_vkDestroyImageView, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateCommandPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateCommandPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateCommandPool, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 19, sizeof(VkCommandPoolCreateInfo), 0, 0},
    {offsetof(args_vkCreateCommandPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateCommandPool, pCommandPool), HANDLES, 1, ONE, ALWAYS, 12, sizeof(VkCommandPool), 0, 0},
    {offsetof(args_vkDestroyCommandPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyCommandPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyCommandPool, commandPool), HANDLE, 0, ONE, ALWAYS, 12, sizeof(((args_vkDestroyCommandPool *)0)->commandPool) / 8, 0, 0},
    {offsetof(args_vkDestroyCommandPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkResetCommandPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkResetCommandPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkResetCommandPool, commandPool), HANDLE, 0, ONE, ALWAYS, 12, sizeof(((args_vkResetCommandPool *)0)->commandPool) / 8, 0, 0},
    {offsetof(args_vkAllocateCommandBuffers, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkAllocateCommandBuffers *)0)->device) / 8, 0, 0},
    {offsetof(args_vkAllocateCommandBuffers, pAllocateInfo), SHAPES, 0, ONE, ALWAYS, 20, sizeof(VkCommandBufferAllocateInfo), 0, 0},
    {offsetof(args_vkAllocateCommandBuffers, pCommandBuffers), HANDLES, 1, VIA, ALWAYS, 5, sizeof(VkCommandBuffer), offsetof(args_vkAllocateCommandBuffers, pAllocateInfo), offsetof(VkCommandBufferAllocateInfo, commandBufferCount)},
    {offsetof(args_vkFreeCommandBuffers, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkFreeCommandBuffers *)0)->device) / 8, 0, 0},
    {offsetof(args_vkFreeCommandBuffers, commandPool), HANDLE, 0, ONE, ALWAYS, 12, sizeof(((args_vkFreeCommandBuffers *)0)->commandPool) / 8, 0, 0},
    {offsetof(args_vkFreeCommandBuffers, pCommandBuffers), HANDLES, 0, WORD, ALWAYS, 5, sizeof(VkCommandBuffer), offsetof(args_vkFreeCommandBuffers, commandBufferCount), 0},
    {offsetof(args_vkBeginCommandBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkBeginCommandBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkBeginCommandBuffer, pBeginInfo), SHAPES, 0, ONE, ALWAYS, 22, sizeof(VkCommandBufferBeginInfo), 0, 0},
    {offsetof(args_vkEndCommandBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkEndCommandBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkResetCommandBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkResetCommandBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer, srcBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdCopyBuffer *)0)->srcBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdCopyBuffer *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkBufferCopy), offsetof(args_vkCmdCopyBuffer, regionCount), 0},
    {offsetof(args_vkCmdCopyImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImage, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdCopyImage *)0)->srcImage) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImage, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdCopyImage *)0)->dstImage) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImage, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkImageCopy), offsetof(args_vkCmdCopyImage, regionCount), 0},
    {offsetof(args_vkCmdCopyBufferToImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyBufferToImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBufferToImage, srcBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdCopyBufferToImage *)0)->srcBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBufferToImage, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdCopyBufferToImage *)0)->dstImage) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBufferToImage, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkBufferImageCopy), offsetof(args_vkCmdCopyBufferToImage, regionCount), 0},
    {offsetof(args_vkCmdCopyImageToBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyImageToBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImageToBuffer, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdCopyImageToBuffer *)0)->srcImage) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImageToBuffer, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdCopyImageToBuffer *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImageToBuffer, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkBufferImageCopy), offsetof(args_vkCmdCopyImageToBuffer, regionCount), 0},
    {offsetof(args_vkCmdUpdateBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdUpdateBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdUpdateBuffer, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdUpdateBuffer *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdUpdateBuffer, pData), PLAIN, 0, LONG, ALWAYS, 0, 1, offsetof(args_vkCmdUpdateBuffer, dataSize), 0},
    {offsetof(args_vkCmdFillBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdFillBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdFillBuffer, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdFillBuffer *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdPipelineBarrier, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdPipelineBarrier *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdPipelineBarrier, pMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 23, sizeof(VkMemoryBarrier), offsetof(args_vkCmdPipelineBarrier, memoryBarrierCount), 0},
    {offsetof(args_vkCmdPipelineBarrier, pBufferMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 24, sizeof(VkBufferMemoryBarrier), offsetof(args_vkCmdPipelineBarrier, bufferMemoryBarrierCount), 0},
    {offsetof(args_vkCmdPipelineBarrier, pImageMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 25, sizeof(VkImageMemoryBarrier), offsetof(args_vkCmdPipelineBarrier, imageMemoryBarrierCount), 0},
    {offsetof(args_vkCmdBeginQuery, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBeginQuery *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBeginQuery, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdBeginQuery *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkCmdEndQuery, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdEndQuery *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdEndQuery, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdEndQuery *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkCmdResetQueryPool, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdResetQueryPool *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdResetQueryPool, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdResetQueryPool *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkCmdWriteTimestamp, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdWriteTimestamp *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdWriteTimestamp, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdWriteTimestamp *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkCmdCopyQueryPoolResults, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyQueryPoolResults *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyQueryPoolResults, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdCopyQueryPoolResults *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkCmdCopyQueryPoolResults, dstBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdCopyQueryPoolResults *)0)->dstBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdExecuteCommands, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdExecuteCommands *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdExecuteCommands, pCommandBuffers), HANDLES, 0, WORD, ALWAYS, 5, sizeof(VkCommandBuffer), offsetof(args_vkCmdExecuteCommands, commandBufferCount), 0},
    {offsetof(args_vkCreateEvent, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateEvent *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateEvent, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 26, sizeof(VkEventCreateInfo), 0, 0},
    {offsetof(args_vkCreateEvent, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateEvent, pEvent), HANDLES, 1, ONE, ALWAYS, 15, sizeof(VkEvent), 0, 0},
    {offsetof(args_vkDestroyEvent, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyEvent *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyEvent, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkDestroyEvent *)0)->event) / 8, 0, 0},
    {offsetof(args_vkDestroyEvent, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetEventStatus, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetEventStatus *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetEventStatus, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkGetEventStatus *)0)->event) / 8, 0, 0},
    {offsetof(args_vkSetEvent, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkSetEvent *)0)->device) / 8, 0, 0},
    {offsetof(args_vkSetEvent, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkSetEvent *)0)->event) / 8, 0, 0},
    {offsetof(args_vkResetEvent, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkResetEvent *)0)->device) / 8, 0, 0},
    {offsetof(args_vkResetEvent, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkResetEvent *)0)->event) / 8, 0, 0},
    {offsetof(args_vkCreateBufferView, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateBufferView *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateBufferView, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 27, sizeof(VkBufferViewCreateInfo), 0, 0},
    {offsetof(args_vkCreateBufferView, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateBufferView, pView), HANDLES, 1, ONE, ALWAYS, 16, sizeof(VkBufferView), 0, 0},
    {offsetof(args_vkDestroyBufferView, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyBufferView *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyBufferView, bufferView), HANDLE, 0, ONE, ALWAYS, 16, sizeof(((args_vkDestroyBufferView *)0)->bufferView) / 8, 0, 0},
    {offsetof(args_vkDestroyBufferView, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateShaderModule, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateShaderModule *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateShaderModule, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 28, sizeof(VkShaderModuleCreateInfo), 0, 0},
    {offsetof(args_vkCreateShaderModule, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateShaderModule, pShaderModule), HANDLES, 1, ONE, ALWAYS, 17, sizeof(VkShaderModule), 0, 0},
    {offsetof(args_vkDestroyShaderModule, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyShaderModule *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyShaderModule, shaderModule), HANDLE, 0, ONE, ALWAYS, 17, sizeof(((args_vkDestroyShaderModule *)0)->shaderModule) / 8, 0, 0},
    {offsetof(args_vkDestroyShaderModule, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreatePipelineCache, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreatePipelineCache *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreatePipelineCache, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 29, sizeof(VkPipelineCacheCreateInfo), 0, 0},
    {offsetof(args_vkCreatePipelineCache, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreatePipelineCache, pPipelineCache), HANDLES, 1, ONE, ALWAYS, 18, sizeof(VkPipelineCache), 0, 0},
    {offsetof(args_vkDestroyPipelineCache, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyPipelineCache *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyPipelineCache, pipelineCache), HANDLE, 0, ONE, ALWAYS, 18, sizeof(((args_vkDestroyPipelineCache *)0)->pipelineCache) / 8, 0, 0},
    {offsetof(args_vkDestroyPipelineCache, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetPipelineCacheData, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetPipelineCacheData *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetPipelineCacheData, pipelineCache), HANDLE, 0, ONE, ALWAYS, 18, sizeof(((args_vkGetPipelineCacheData *)0)->pipelineCache) / 8, 0, 0},
    {offsetof(args_vkGetPipelineCacheData, pDataSize), PLAIN, 1, ONE, ALWAYS, 0, sizeof(size_t), 0, 0},
    {offsetof(args_vkGetPipelineCacheData, pData), PLAIN, 1, LONG_AT, ALWAYS, 0, 1, offsetof(args_vkGetPipelineCacheData, pDataSize), 0},
    {offsetof(args_vkMergePipelineCaches, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkMergePipelineCaches *)0)->device) / 8, 0, 0},
    {offsetof(args_vkMergePipelineCaches, dstCache), HANDLE, 0, ONE, ALWAYS, 18, sizeof(((args_vkMergePipelineCaches *)0)->dstCache) / 8, 0, 0},
    {offsetof(args_vkMergePipelineCaches, pSrcCaches), HANDLES, 0, WORD, ALWAYS, 18, sizeof(VkPipelineCache), offsetof(args_vkMergePipelineCaches, srcCacheCount), 0},
    {offsetof(args_vkCreateComputePipelines, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateComputePipelines *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateComputePipelines, pipelineCache), HANDLE, 0, ONE, ALWAYS, 18, sizeof(((args_vkCreateComputePipelines *)0)->pipelineCache) / 8, 0, 0},
    {offsetof(args_vkCreateComputePipelines, pCreateInfos), SHAPES, 0, WORD, ALWAYS, 32, sizeof(VkComputePipelineCreateInfo), offsetof(args_vkCreateComputePipelines, createInfoCount), 0},
    {offsetof(args_vkCreateComputePipelines, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateComputePipelines, pPipelines), HANDLES, 1, WORD, ALWAYS, 20, sizeof(VkPipeline), offsetof(args_vkCreateComputePipelines, createInfoCount), 0},
    {offsetof(args_vkDestroyPipeline, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyPipeline *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyPipeline, pipeline), HANDLE, 0, ONE, ALWAYS, 20, sizeof(((args_vkDestroyPipeline *)0)->pipeline) / 8, 0, 0},
    {offsetof(args_vkDestroyPipeline, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreatePipelineLayout, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreatePipelineLayout *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreatePipelineLayout, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 33, sizeof(VkPipelineLayoutCreateInfo), 0, 0},
    {offsetof(args_vkCreatePipelineLayout, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreatePipelineLayout, pPipelineLayout), HANDLES, 1, ONE, ALWAYS, 19, sizeof(VkPipelineLayout), 0, 0},
    {offsetof(args_vkDestroyPipelineLayout, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyPipelineLayout *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyPipelineLayout, pipelineLayout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((args_vkDestroyPipelineLayout *)0)->pipelineLayout) / 8, 0, 0},
    {offsetof(args_vkDestroyPipelineLayout, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateSampler, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateSampler *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateSampler, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 34, sizeof(VkSamplerCreateInfo), 0, 0},
    {offsetof(args_vkCreateSampler, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateSampler, pSampler), HANDLES, 1, ONE, ALWAYS, 22, sizeof(VkSampler), 0, 0},
    {offsetof(args_vkDestroySampler, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroySampler *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroySampler, sampler), HANDLE, 0, ONE, ALWAYS, 22, sizeof(((args_vkDestroySampler *)0)->sampler) / 8, 0, 0},
    {offsetof(args_vkDestroySampler, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDescriptorSetLayout, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateDescriptorSetLayout *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateDescriptorSetLayout, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 36, sizeof(VkDescriptorSetLayoutCreateInfo), 0, 0},
    {offsetof(args_vkCreateDescriptorSetLayout, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDescriptorSetLayout, pSetLayout), HANDLES, 1, ONE, ALWAYS, 21, sizeof(VkDescriptorSetLayout), 0, 0},
    {offsetof(args_vkDestroyDescriptorSetLayout, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyDescriptorSetLayout *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorSetLayout, descriptorSetLayout), HANDLE, 0, ONE, ALWAYS, 21, sizeof(((args_vkDestroyDescriptorSetLayout *)0)->descriptorSetLayout) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorSetLayout, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDescriptorPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateDescriptorPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateDescriptorPool, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 37, sizeof(VkDescriptorPoolCreateInfo), 0, 0},
    {offsetof(args_vkCreateDescriptorPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDescriptorPool, pDescriptorPool), HANDLES, 1, ONE, ALWAYS, 23, sizeof(VkDescriptorPool), 0, 0},
    {offsetof(args_vkDestroyDescriptorPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyDescriptorPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorPool, descriptorPool), HANDLE, 0, ONE, ALWAYS, 23, sizeof(((args_vkDestroyDescriptorPool *)0)->descriptorPool) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorPool, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkResetDescriptorPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkResetDescriptorPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkResetDescriptorPool, descriptorPool), HANDLE, 0, ONE, ALWAYS, 23, sizeof(((args_vkResetDescriptorPool *)0)->descriptorPool) / 8, 0, 0},
    {offsetof(args_vkAllocateDescriptorSets, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkAllocateDescriptorSets *)0)->device) / 8, 0, 0},
    {offsetof(args_vkAllocateDescriptorSets, pAllocateInfo), SHAPES, 0, ONE, ALWAYS, 38, sizeof(VkDescriptorSetAllocateInfo), 0, 0},
    {offsetof(args_vkAllocateDescriptorSets, pDescriptorSets), HANDLES, 1, VIA, ALWAYS, 24, sizeof(VkDescriptorSet), offsetof(args_vkAllocateDescriptorSets, pAllocateInfo), offsetof(VkDescriptorSetAllocateInfo, descriptorSetCount)},
    {offsetof(args_vkFreeDescriptorSets, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkFreeDescriptorSets *)0)->device) / 8, 0, 0},
    {offsetof(args_vkFreeDescriptorSets, descriptorPool), HANDLE, 0, ONE, ALWAYS, 23, sizeof(((args_vkFreeDescriptorSets *)0)->descriptorPool) / 8, 0, 0},
    {offsetof(args_vkFreeDescriptorSets, pDescriptorSets), HANDLES, 0, WORD, ALWAYS, 24, sizeof(VkDescriptorSet), offsetof(args_vkFreeDescriptorSets, descriptorSetCount), 0},
    {offsetof(args_vkUpdateDescriptorSets, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkUpdateDescriptorSets *)0)->device) / 8, 0, 0},
    {offsetof(args_vkUpdateDescriptorSets, pDescriptorWrites), SHAPES, 0, WORD, ALWAYS, 41, sizeof(VkWriteDescriptorSet), offsetof(args_vkUpdateDescriptorSets, descriptorWriteCount), 0},
    {offsetof(args_vkUpdateDescriptorSets, pDescriptorCopies), SHAPES, 0, WORD, ALWAYS, 42, sizeof(VkCopyDescriptorSet), offsetof(args_vkUpdateDescriptorSets, descriptorCopyCount), 0},
    {offsetof(args_vkCmdBindPipeline, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBindPipeline *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindPipeline, pipeline), HANDLE, 0, ONE, ALWAYS, 20, sizeof(((args_vkCmdBindPipeline *)0)->pipeline) / 8, 0, 0},
    {offsetof(args_vkCmdBindDescriptorSets, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBindDescriptorSets *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindDescriptorSets, layout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((args_vkCmdBindDescriptorSets *)0)->layout) / 8, 0, 0},
    {offsetof(args_vkCmdBindDescriptorSets, pDescriptorSets), HANDLES, 0, WORD, ALWAYS, 24, sizeof(VkDescriptorSet), offsetof(args_vkCmdBindDescriptorSets, descriptorSetCount), 0},
    {offsetof(args_vkCmdBindDescriptorSets, pDynamicOffsets), PLAIN, 0, WORD, ALWAYS, 0, sizeof(uint32_t), offsetof(args_vkCmdBindDescriptorSets, dynamicOffsetCount), 0},
    {offsetof(args_vkCmdClearColorImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdClearColorImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdClearColorImage, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdClearColorImage *)0)->image) / 8, 0, 0},
    {offsetof(args_vkCmdClearColorImage, pColor), PLAIN, 0, ONE, ALWAYS, 0, sizeof(VkClearColorValue), 0, 0},
    {offsetof(args_vkCmdClearColorImage, pRanges), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkImageSubresourceRange), offsetof(args_vkCmdClearColorImage, rangeCount), 0},
    {offsetof(args_vkCmdDispatch, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDispatch *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDispatchIndirect, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDispatchIndirect *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDispatchIndirect, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDispatchIndirect *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetEvent, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetEvent *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetEvent, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkCmdSetEvent *)0)->event) / 8, 0, 0},
    {offsetof(args_vkCmdResetEvent, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdResetEvent *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdResetEvent, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkCmdResetEvent *)0)->event) / 8, 0, 0},
    {offsetof(args_vkCmdWaitEvents, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdWaitEvents *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdWaitEvents, pEvents), HANDLES, 0, WORD, ALWAYS, 15, sizeof(VkEvent), offsetof(args_vkCmdWaitEvents, eventCount), 0},
    {offsetof(args_vkCmdWaitEvents, pMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 23, sizeof(VkMemoryBarrier), offsetof(args_vkCmdWaitEvents, memoryBarrierCount), 0},
    {offsetof(args_vkCmdWaitEvents, pBufferMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 24, sizeof(VkBufferMemoryBarrier), offsetof(args_vkCmdWaitEvents, bufferMemoryBarrierCount), 0},
    {offsetof(args_vkCmdWaitEvents, pImageMemoryBarriers), SHAPES, 0, WORD, ALWAYS, 25, sizeof(VkImageMemoryBarrier), offsetof(args_vkCmdWaitEvents, imageMemoryBarrierCount), 0},
    {offsetof(args_vkCmdPushConstants, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdPushConstants *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdPushConstants, layout), HANDLE, 0, ONE, ALWAYS, 19, sizeof(((args_vkCmdPushConstants *)0)->layout) / 8, 0, 0},
    {offsetof(args_vkCmdPushConstants, pValues), PLAIN, 0, WORD, ALWAYS, 0, 1, offsetof(args_vkCmdPushConstants, size), 0},
    {offsetof(args_vkCreateGraphicsPipelines, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateGraphicsPipelines *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateGraphicsPipelines, pipelineCache), HANDLE, 0, ONE, ALWAYS, 18, sizeof(((args_vkCreateGraphicsPipelines *)0)->pipelineCache) / 8, 0, 0},
    {offsetof(args_vkCreateGraphicsPipelines, pCreateInfos), SHAPES, 0, WORD, ALWAYS, 52, sizeof(VkGraphicsPipelineCreateInfo), offsetof(args_vkCreateGraphicsPipelines, createInfoCount), 0},
    {offsetof(args_vkCreateGraphicsPipelines, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateGraphicsPipelines, pPipelines), HANDLES, 1, WORD, ALWAYS, 20, sizeof(VkPipeline), offsetof(args_vkCreateGraphicsPipelines, createInfoCount), 0},
    {offsetof(args_vkCreateFramebuffer, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateFramebuffer *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateFramebuffer, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 53, sizeof(VkFramebufferCreateInfo), 0, 0},
    {offsetof(args_vkCreateFramebuffer, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateFramebuffer, pFramebuffer), HANDLES, 1, ONE, ALWAYS, 14, sizeof(VkFramebuffer), 0, 0},
    {offsetof(args_vkDestroyFramebuffer, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyFramebuffer *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyFramebuffer, framebuffer), HANDLE, 0, ONE, ALWAYS, 14, sizeof(((args_vkDestroyFramebuffer *)0)->framebuffer) / 8, 0, 0},
    {offsetof(args_vkDestroyFramebuffer, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateRenderPass, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateRenderPass *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateRenderPass, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 55, sizeof(VkRenderPassCreateInfo), 0, 0},
    {offsetof(args_vkCreateRenderPass, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateRenderPass, pRenderPass), HANDLES, 1, ONE, ALWAYS, 13, sizeof(VkRenderPass), 0, 0},
    {offsetof(args_vkDestroyRenderPass, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyRenderPass *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyRenderPass, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((args_vkDestroyRenderPass *)0)->renderPass) / 8, 0, 0},
    {offsetof(args_vkDestroyRenderPass, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetRenderAreaGranularity, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetRenderAreaGranularity *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetRenderAreaGranularity, renderPass), HANDLE, 0, ONE, ALWAYS, 13, sizeof(((args_vkGetRenderAreaGranularity *)0)->renderPass) / 8, 0, 0},
    {offsetof(args_vkGetRenderAreaGranularity, pGranularity), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkExtent2D), 0, 0},
    {offsetof(args_vkCmdSetViewport, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetViewport *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetViewport, pViewports), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkViewport), offsetof(args_vkCmdSetViewport, viewportCount), 0},
    {offsetof(args_vkCmdSetScissor, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetScissor *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetScissor, pScissors), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkRect2D), offsetof(args_vkCmdSetScissor, scissorCount), 0},
    {offsetof(args_vkCmdSetLineWidth, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetLineWidth *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthBias, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthBias *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetBlendConstants, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetBlendConstants *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetBlendConstants, blendConstants), PLAIN, 0, ONE, ALWAYS, 0, sizeof(float[4]), 0, 0},
    {offsetof(args_vkCmdSetDepthBounds, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthBounds *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetStencilCompareMask, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetStencilCompareMask *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetStencilWriteMask, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetStencilWriteMask *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetStencilReference, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetStencilReference *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindIndexBuffer, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBindIndexBuffer *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindIndexBuffer, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdBindIndexBuffer *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindVertexBuffers, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBindVertexBuffers *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindVertexBuffers, pBuffers), HANDLES, 0, WORD, ALWAYS, 8, sizeof(VkBuffer), offsetof(args_vkCmdBindVertexBuffers, bindingCount), 0},
    {offsetof(args_vkCmdBindVertexBuffers, pOffsets), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDeviceSize), offsetof(args_vkCmdBindVertexBuffers, bindingCount), 0},
    {offsetof(args_vkCmdDraw, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDraw *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexed, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDrawIndexed *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndirect, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDrawIndirect *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndirect, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndirect *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexedIndirect, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDrawIndexedIndirect *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexedIndirect, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndexedIndirect *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdBlitImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBlitImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBlitImage, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdBlitImage *)0)->srcImage) / 8, 0, 0},
    {offsetof(args_vkCmdBlitImage, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdBlitImage *)0)->dstImage) / 8, 0, 0},
    {offsetof(args_vkCmdBlitImage, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkImageBlit), offsetof(args_vkCmdBlitImage, regionCount), 0},
    {offsetof(args_vkCmdClearDepthStencilImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdClearDepthStencilImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdClearDepthStencilImage, image), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdClearDepthStencilImage *)0)->image) / 8, 0, 0},
    {offsetof(args_vkCmdClearDepthStencilImage, pDepthStencil), PLAIN, 0, ONE, ALWAYS, 0, sizeof(VkClearDepthStencilValue), 0, 0},
    {offsetof(args_vkCmdClearDepthStencilImage, pRanges), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkImageSubresourceRange), offsetof(args_vkCmdClearDepthStencilImage, rangeCount), 0},
    {offsetof(args_vkCmdClearAttachments, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdClearAttachments *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdClearAttachments, pAttachments), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkClearAttachment), offsetof(args_vkCmdClearAttachments, attachmentCount), 0},
    {offsetof(args_vkCmdClearAttachments, pRects), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkClearRect), offsetof(args_vkCmdClearAttachments, rectCount), 0},
    {offsetof(args_vkCmdResolveImage, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdResolveImage *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdResolveImage, srcImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdResolveImage *)0)->srcImage) / 8, 0, 0},
    {offsetof(args_vkCmdResolveImage, dstImage), HANDLE, 0, ONE, ALWAYS, 9, sizeof(((args_vkCmdResolveImage *)0)->dstImage) / 8, 0, 0},
    {offsetof(args_vkCmdResolveImage, pRegions), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkImageResolve), offsetof(args_vkCmdResolveImage, regionCount), 0},
    {offsetof(args_vkCmdBeginRenderPass, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBeginRenderPass *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBeginRenderPass, pRenderPassBegin), SHAPES, 0, ONE, ALWAYS, 56, sizeof(VkRenderPassBeginInfo), 0, 0},
    {offsetof(args_vkCmdNextSubpass, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdNextSubpass *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdEndRenderPass, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdEndRenderPass *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkEnumerateInstanceVersion, pApiVersion), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkBindBufferMemory2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkBindBufferMemory2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkBindBufferMemory2, pBindInfos), SHAPES, 0, WORD, ALWAYS, 57, sizeof(VkBindBufferMemoryInfo), offsetof(args_vkBindBufferMemory2, bindInfoCount), 0},
    {offsetof(args_vkBindImageMemory2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkBindImageMemory2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkBindImageMemory2, pBindInfos), SHAPES, 0, WORD, ALWAYS, 58, sizeof(VkBindImageMemoryInfo), offsetof(args_vkBindImageMemory2, bindInfoCount), 0},
    {offsetof(args_vkGetDeviceGroupPeerMemoryFeatures, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceGroupPeerMemoryFeatures *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceGroupPeerMemoryFeatures, pPeerMemoryFeatures), PLAIN, 1, ONE, ALWAYS, 0, sizeof(VkPeerMemoryFeatureFlags), 0, 0},
    {offsetof(args_vkCmdSetDeviceMask, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDeviceMask *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkEnumeratePhysicalDeviceGroups, instance), HANDLE, 0, ONE, ALWAYS, 0, sizeof(((args_vkEnumeratePhysicalDeviceGroups *)0)->instance) / 8, 0, 0},
    {offsetof(args_vkEnumeratePhysicalDeviceGroups, pPhysicalDeviceGroupCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkEnumeratePhysicalDeviceGroups, pPhysicalDeviceGroupProperties), SHAPES, 1, WORD_AT, ALWAYS, 59, sizeof(VkPhysicalDeviceGroupProperties), offsetof(args_vkEnumeratePhysicalDeviceGroups, pPhysicalDeviceGroupCount), 0},
    {offsetof(args_vkGetImageMemoryRequirements2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetImageMemoryRequirements2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetImageMemoryRequirements2, pInfo), SHAPES, 0, ONE, ALWAYS, 60, sizeof(VkImageMemoryRequirementsInfo2), 0, 0},
    {offsetof(args_vkGetImageMemoryRequirements2, pMemoryRequirements), SHAPES, 1, ONE, ALWAYS, 61, sizeof(VkMemoryRequirements2), 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetBufferMemoryRequirements2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements2, pInfo), SHAPES, 0, ONE, ALWAYS, 62, sizeof(VkBufferMemoryRequirementsInfo2), 0, 0},
    {offsetof(args_vkGetBufferMemoryRequirements2, pMemoryRequirements), SHAPES, 1, ONE, ALWAYS, 61, sizeof(VkMemoryRequirements2), 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetImageSparseMemoryRequirements2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements2, pInfo), SHAPES, 0, ONE, ALWAYS, 63, sizeof(VkImageSparseMemoryRequirementsInfo2), 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements2, pSparseMemoryRequirementCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetImageSparseMemoryRequirements2, pSparseMemoryRequirements), SHAPES, 1, WORD_AT, ALWAYS, 64, sizeof(VkSparseImageMemoryRequirements2), offsetof(args_vkGetImageSparseMemoryRequirements2, pSparseMemoryRequirementCount), 0},
    {offsetof(args_vkGetPhysicalDeviceFeatures2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceFeatures2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFeatures2, pFeatures), SHAPES, 1, ONE, ALWAYS, 65, sizeof(VkPhysicalDeviceFeatures2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceProperties2, pProperties), SHAPES, 1, ONE, ALWAYS, 66, sizeof(VkPhysicalDeviceProperties2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFormatProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceFormatProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceFormatProperties2, pFormatProperties), SHAPES, 1, ONE, ALWAYS, 67, sizeof(VkFormatProperties2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceImageFormatProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceImageFormatProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceImageFormatProperties2, pImageFormatInfo), SHAPES, 0, ONE, ALWAYS, 68, sizeof(VkPhysicalDeviceImageFormatInfo2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceImageFormatProperties2, pImageFormatProperties), SHAPES, 1, ONE, ALWAYS, 69, sizeof(VkImageFormatProperties2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceQueueFamilyProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties2, pQueueFamilyPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties2, pQueueFamilyProperties), SHAPES, 1, WORD_AT, ALWAYS, 70, sizeof(VkQueueFamilyProperties2), offsetof(args_vkGetPhysicalDeviceQueueFamilyProperties2, pQueueFamilyPropertyCount), 0},
    {offsetof(args_vkGetPhysicalDeviceMemoryProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceMemoryProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceMemoryProperties2, pMemoryProperties), SHAPES, 1, ONE, ALWAYS, 71, sizeof(VkPhysicalDeviceMemoryProperties2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties2, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceSparseImageFormatProperties2 *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties2, pFormatInfo), SHAPES, 0, ONE, ALWAYS, 72, sizeof(VkPhysicalDeviceSparseImageFormatInfo2), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties2, pPropertyCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties2, pProperties), SHAPES, 1, WORD_AT, ALWAYS, 73, sizeof(VkSparseImageFormatProperties2), offsetof(args_vkGetPhysicalDeviceSparseImageFormatProperties2, pPropertyCount), 0},
    {offsetof(args_vkTrimCommandPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkTrimCommandPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkTrimCommandPool, commandPool), HANDLE, 0, ONE, ALWAYS, 12, sizeof(((args_vkTrimCommandPool *)0)->commandPool) / 8, 0, 0},
    {offsetof(args_vkGetDeviceQueue2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceQueue2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceQueue2, pQueueInfo), SHAPES, 0, ONE, ALWAYS, 74, sizeof(VkDeviceQueueInfo2), 0, 0},
    {offsetof(args_vkGetDeviceQueue2, pQueue), HANDLES, 1, ONE, ALWAYS, 3, sizeof(VkQueue), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalBufferProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceExternalBufferProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalBufferProperties, pExternalBufferInfo), SHAPES, 0, ONE, ALWAYS, 75, sizeof(VkPhysicalDeviceExternalBufferInfo), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalBufferProperties, pExternalBufferProperties), SHAPES, 1, ONE, ALWAYS, 76, sizeof(VkExternalBufferProperties), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalFenceProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceExternalFenceProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalFenceProperties, pExternalFenceInfo), SHAPES, 0, ONE, ALWAYS, 77, sizeof(VkPhysicalDeviceExternalFenceInfo), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalFenceProperties, pExternalFenceProperties), SHAPES, 1, ONE, ALWAYS, 78, sizeof(VkExternalFenceProperties), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalSemaphoreProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceExternalSemaphoreProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalSemaphoreProperties, pExternalSemaphoreInfo), SHAPES, 0, ONE, ALWAYS, 79, sizeof(VkPhysicalDeviceExternalSemaphoreInfo), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceExternalSemaphoreProperties, pExternalSemaphoreProperties), SHAPES, 1, ONE, ALWAYS, 80, sizeof(VkExternalSemaphoreProperties), 0, 0},
    {offsetof(args_vkCmdDispatchBase, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDispatchBase *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCreateDescriptorUpdateTemplate, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateDescriptorUpdateTemplate *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateDescriptorUpdateTemplate, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 81, sizeof(VkDescriptorUpdateTemplateCreateInfo), 0, 0},
    {offsetof(args_vkCreateDescriptorUpdateTemplate, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateDescriptorUpdateTemplate, pDescriptorUpdateTemplate), HANDLES, 1, ONE, ALWAYS, 25, sizeof(VkDescriptorUpdateTemplate), 0, 0},
    {offsetof(args_vkDestroyDescriptorUpdateTemplate, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyDescriptorUpdateTemplate *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorUpdateTemplate, descriptorUpdateTemplate), HANDLE, 0, ONE, ALWAYS, 25, sizeof(((args_vkDestroyDescriptorUpdateTemplate *)0)->descriptorUpdateTemplate) / 8, 0, 0},
    {offsetof(args_vkDestroyDescriptorUpdateTemplate, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkUpdateDescriptorSetWithTemplate, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkUpdateDescriptorSetWithTemplate *)0)->device) / 8, 0, 0},
    {offsetof(args_vkUpdateDescriptorSetWithTemplate, descriptorSet), HANDLE, 0, ONE, ALWAYS, 24, sizeof(((args_vkUpdateDescriptorSetWithTemplate *)0)->descriptorSet) / 8, 0, 0},
    {offsetof(args_vkUpdateDescriptorSetWithTemplate, descriptorUpdateTemplate), HANDLE, 0, ONE, ALWAYS, 25, sizeof(((args_vkUpdateDescriptorSetWithTemplate *)0)->descriptorUpdateTemplate) / 8, 0, 0},
    {offsetof(args_vkUpdateDescriptorSetWithTemplate, pData), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetDescriptorSetLayoutSupport, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDescriptorSetLayoutSupport *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDescriptorSetLayoutSupport, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 36, sizeof(VkDescriptorSetLayoutCreateInfo), 0, 0},
    {offsetof(args_vkGetDescriptorSetLayoutSupport, pSupport), SHAPES, 1, ONE, ALWAYS, 82, sizeof(VkDescriptorSetLayoutSupport), 0, 0},
    {offsetof(args_vkCreateSamplerYcbcrConversion, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateSamplerYcbcrConversion *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateSamplerYcbcrConversion, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 83, sizeof(VkSamplerYcbcrConversionCreateInfo), 0, 0},
    {offsetof(args_vkCreateSamplerYcbcrConversion, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateSamplerYcbcrConversion, pYcbcrConversion), HANDLES, 1, ONE, ALWAYS, 26, sizeof(VkSamplerYcbcrConversion), 0, 0},
    {offsetof(args_vkDestroySamplerYcbcrConversion, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroySamplerYcbcrConversion *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroySamplerYcbcrConversion, ycbcrConversion), HANDLE, 0, ONE, ALWAYS, 26, sizeof(((args_vkDestroySamplerYcbcrConversion *)0)->ycbcrConversion) / 8, 0, 0},
    {offsetof(args_vkDestroySamplerYcbcrConversion, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkResetQueryPool, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkResetQueryPool *)0)->device) / 8, 0, 0},
    {offsetof(args_vkResetQueryPool, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkResetQueryPool *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkGetSemaphoreCounterValue, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetSemaphoreCounterValue *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetSemaphoreCounterValue, semaphore), HANDLE, 0, ONE, ALWAYS, 4, sizeof(((args_vkGetSemaphoreCounterValue *)0)->semaphore) / 8, 0, 0},
    {offsetof(args_vkGetSemaphoreCounterValue, pValue), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint64_t), 0, 0},
    {offsetof(args_vkWaitSemaphores, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkWaitSemaphores *)0)->device) / 8, 0, 0},
    {offsetof(args_vkWaitSemaphores, pWaitInfo), SHAPES, 0, ONE, ALWAYS, 84, sizeof(VkSemaphoreWaitInfo), 0, 0},
    {offsetof(args_vkSignalSemaphore, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkSignalSemaphore *)0)->device) / 8, 0, 0},
    {offsetof(args_vkSignalSemaphore, pSignalInfo), SHAPES, 0, ONE, ALWAYS, 85, sizeof(VkSemaphoreSignalInfo), 0, 0},
    {offsetof(args_vkGetBufferDeviceAddress, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetBufferDeviceAddress *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetBufferDeviceAddress, pInfo), SHAPES, 0, ONE, ALWAYS, 86, sizeof(VkBufferDeviceAddressInfo), 0, 0},
    {offsetof(args_vkGetBufferOpaqueCaptureAddress, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetBufferOpaqueCaptureAddress *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetBufferOpaqueCaptureAddress, pInfo), SHAPES, 0, ONE, ALWAYS, 86, sizeof(VkBufferDeviceAddressInfo), 0, 0},
    {offsetof(args_vkGetDeviceMemoryOpaqueCaptureAddress, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceMemoryOpaqueCaptureAddress *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceMemoryOpaqueCaptureAddress, pInfo), SHAPES, 0, ONE, ALWAYS, 87, sizeof(VkDeviceMemoryOpaqueCaptureAddressInfo), 0, 0},
    {offsetof(args_vkCmdDrawIndirectCount, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDrawIndirectCount *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndirectCount, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndirectCount *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndirectCount, countBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndirectCount *)0)->countBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexedIndirectCount, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdDrawIndexedIndirectCount *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexedIndirectCount, buffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndexedIndirectCount *)0)->buffer) / 8, 0, 0},
    {offsetof(args_vkCmdDrawIndexedIndirectCount, countBuffer), HANDLE, 0, ONE, ALWAYS, 8, sizeof(((args_vkCmdDrawIndexedIndirectCount *)0)->countBuffer) / 8, 0, 0},
    {offsetof(args_vkCreateRenderPass2, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreateRenderPass2 *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreateRenderPass2, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 92, sizeof(VkRenderPassCreateInfo2), 0, 0},
    {offsetof(args_vkCreateRenderPass2, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreateRenderPass2, pRenderPass), HANDLES, 1, ONE, ALWAYS, 13, sizeof(VkRenderPass), 0, 0},
    {offsetof(args_vkCmdBeginRenderPass2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBeginRenderPass2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBeginRenderPass2, pRenderPassBegin), SHAPES, 0, ONE, ALWAYS, 56, sizeof(VkRenderPassBeginInfo), 0, 0},
    {offsetof(args_vkCmdBeginRenderPass2, pSubpassBeginInfo), SHAPES, 0, ONE, ALWAYS, 93, sizeof(VkSubpassBeginInfo), 0, 0},
    {offsetof(args_vkCmdNextSubpass2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdNextSubpass2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdNextSubpass2, pSubpassBeginInfo), SHAPES, 0, ONE, ALWAYS, 93, sizeof(VkSubpassBeginInfo), 0, 0},
    {offsetof(args_vkCmdNextSubpass2, pSubpassEndInfo), SHAPES, 0, ONE, ALWAYS, 94, sizeof(VkSubpassEndInfo), 0, 0},
    {offsetof(args_vkCmdEndRenderPass2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdEndRenderPass2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdEndRenderPass2, pSubpassEndInfo), SHAPES, 0, ONE, ALWAYS, 94, sizeof(VkSubpassEndInfo), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceToolProperties, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceToolProperties *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceToolProperties, pToolCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceToolProperties, pToolProperties), SHAPES, 1, WORD_AT, ALWAYS, 95, sizeof(VkPhysicalDeviceToolProperties), offsetof(args_vkGetPhysicalDeviceToolProperties, pToolCount), 0},
    {offsetof(args_vkCreatePrivateDataSlot, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkCreatePrivateDataSlot *)0)->device) / 8, 0, 0},
    {offsetof(args_vkCreatePrivateDataSlot, pCreateInfo), SHAPES, 0, ONE, ALWAYS, 96, sizeof(VkPrivateDataSlotCreateInfo), 0, 0},
    {offsetof(args_vkCreatePrivateDataSlot, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkCreatePrivateDataSlot, pPrivateDataSlot), HANDLES, 1, ONE, ALWAYS, 27, sizeof(VkPrivateDataSlot), 0, 0},
    {offsetof(args_vkDestroyPrivateDataSlot, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkDestroyPrivateDataSlot *)0)->device) / 8, 0, 0},
    {offsetof(args_vkDestroyPrivateDataSlot, privateDataSlot), HANDLE, 0, ONE, ALWAYS, 27, sizeof(((args_vkDestroyPrivateDataSlot *)0)->privateDataSlot) / 8, 0, 0},
    {offsetof(args_vkDestroyPrivateDataSlot, pAllocator), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkSetPrivateData, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkSetPrivateData *)0)->device) / 8, 0, 0},
    {offsetof(args_vkSetPrivateData, privateDataSlot), HANDLE, 0, ONE, ALWAYS, 27, sizeof(((args_vkSetPrivateData *)0)->privateDataSlot) / 8, 0, 0},
    {offsetof(args_vkGetPrivateData, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetPrivateData *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetPrivateData, privateDataSlot), HANDLE, 0, ONE, ALWAYS, 27, sizeof(((args_vkGetPrivateData *)0)->privateDataSlot) / 8, 0, 0},
    {offsetof(args_vkGetPrivateData, pData), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint64_t), 0, 0},
    {offsetof(args_vkCmdPipelineBarrier2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdPipelineBarrier2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdPipelineBarrier2, pDependencyInfo), SHAPES, 0, ONE, ALWAYS, 100, sizeof(VkDependencyInfo), 0, 0},
    {offsetof(args_vkCmdWriteTimestamp2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdWriteTimestamp2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdWriteTimestamp2, queryPool), HANDLE, 0, ONE, ALWAYS, 10, sizeof(((args_vkCmdWriteTimestamp2 *)0)->queryPool) / 8, 0, 0},
    {offsetof(args_vkQueueSubmit2, queue), HANDLE, 0, ONE, ALWAYS, 3, sizeof(((args_vkQueueSubmit2 *)0)->queue) / 8, 0, 0},
    {offsetof(args_vkQueueSubmit2, pSubmits), SHAPES, 0, WORD, ALWAYS, 103, sizeof(VkSubmitInfo2), offsetof(args_vkQueueSubmit2, submitCount), 0},
    {offsetof(args_vkQueueSubmit2, fence), HANDLE, 0, ONE, ALWAYS, 6, sizeof(((args_vkQueueSubmit2 *)0)->fence) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyBuffer2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBuffer2, pCopyBufferInfo), SHAPES, 0, ONE, ALWAYS, 105, sizeof(VkCopyBufferInfo2), 0, 0},
    {offsetof(args_vkCmdCopyImage2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyImage2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImage2, pCopyImageInfo), SHAPES, 0, ONE, ALWAYS, 107, sizeof(VkCopyImageInfo2), 0, 0},
    {offsetof(args_vkCmdCopyBufferToImage2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyBufferToImage2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyBufferToImage2, pCopyBufferToImageInfo), SHAPES, 0, ONE, ALWAYS, 109, sizeof(VkCopyBufferToImageInfo2), 0, 0},
    {offsetof(args_vkCmdCopyImageToBuffer2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdCopyImageToBuffer2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdCopyImageToBuffer2, pCopyImageToBufferInfo), SHAPES, 0, ONE, ALWAYS, 110, sizeof(VkCopyImageToBufferInfo2), 0, 0},
    {offsetof(args_vkGetDeviceBufferMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceBufferMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceBufferMemoryRequirements, pInfo), SHAPES, 0, ONE, ALWAYS, 111, sizeof(VkDeviceBufferMemoryRequirements), 0, 0},
    {offsetof(args_vkGetDeviceBufferMemoryRequirements, pMemoryRequirements), SHAPES, 1, ONE, ALWAYS, 61, sizeof(VkMemoryRequirements2), 0, 0},
    {offsetof(args_vkGetDeviceImageMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceImageMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceImageMemoryRequirements, pInfo), SHAPES, 0, ONE, ALWAYS, 112, sizeof(VkDeviceImageMemoryRequirements), 0, 0},
    {offsetof(args_vkGetDeviceImageMemoryRequirements, pMemoryRequirements), SHAPES, 1, ONE, ALWAYS, 61, sizeof(VkMemoryRequirements2), 0, 0},
    {offsetof(args_vkGetDeviceImageSparseMemoryRequirements, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetDeviceImageSparseMemoryRequirements *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetDeviceImageSparseMemoryRequirements, pInfo), SHAPES, 0, ONE, ALWAYS, 112, sizeof(VkDeviceImageMemoryRequirements), 0, 0},
    {offsetof(args_vkGetDeviceImageSparseMemoryRequirements, pSparseMemoryRequirementCount), PLAIN, 1, ONE, ALWAYS, 0, sizeof(uint32_t), 0, 0},
    {offsetof(args_vkGetDeviceImageSparseMemoryRequirements, pSparseMemoryRequirements), SHAPES, 1, WORD_AT, ALWAYS, 64, sizeof(VkSparseImageMemoryRequirements2), offsetof(args_vkGetDeviceImageSparseMemoryRequirements, pSparseMemoryRequirementCount), 0},
    {offsetof(args_vkCmdSetEvent2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetEvent2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetEvent2, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkCmdSetEvent2 *)0)->event) / 8, 0, 0},
    {offsetof(args_vkCmdSetEvent2, pDependencyInfo), SHAPES, 0, ONE, ALWAYS, 100, sizeof(VkDependencyInfo), 0, 0},
    {offsetof(args_vkCmdResetEvent2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdResetEvent2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdResetEvent2, event), HANDLE, 0, ONE, ALWAYS, 15, sizeof(((args_vkCmdResetEvent2 *)0)->event) / 8, 0, 0},
    {offsetof(args_vkCmdWaitEvents2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdWaitEvents2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdWaitEvents2, pEvents), HANDLES, 0, WORD, ALWAYS, 15, sizeof(VkEvent), offsetof(args_vkCmdWaitEvents2, eventCount), 0},
    {offsetof(args_vkCmdWaitEvents2, pDependencyInfos), SHAPES, 0, WORD, ALWAYS, 100, sizeof(VkDependencyInfo), offsetof(args_vkCmdWaitEvents2, eventCount), 0},
    {offsetof(args_vkCmdBlitImage2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBlitImage2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBlitImage2, pBlitImageInfo), SHAPES, 0, ONE, ALWAYS, 114, sizeof(VkBlitImageInfo2), 0, 0},
    {offsetof(args_vkCmdResolveImage2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdResolveImage2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdResolveImage2, pResolveImageInfo), SHAPES, 0, ONE, ALWAYS, 116, sizeof(VkResolveImageInfo2), 0, 0},
    {offsetof(args_vkCmdBeginRendering, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBeginRendering *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBeginRendering, pRenderingInfo), SHAPES, 0, ONE, ALWAYS, 118, sizeof(VkRenderingInfo), 0, 0},
    {offsetof(args_vkCmdEndRendering, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdEndRendering *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetCullMode, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetCullMode *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetFrontFace, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetFrontFace *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetPrimitiveTopology, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetPrimitiveTopology *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetViewportWithCount, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetViewportWithCount *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetViewportWithCount, pViewports), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkViewport), offsetof(args_vkCmdSetViewportWithCount, viewportCount), 0},
    {offsetof(args_vkCmdSetScissorWithCount, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetScissorWithCount *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetScissorWithCount, pScissors), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkRect2D), offsetof(args_vkCmdSetScissorWithCount, scissorCount), 0},
    {offsetof(args_vkCmdBindVertexBuffers2, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdBindVertexBuffers2 *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdBindVertexBuffers2, pBuffers), HANDLES, 0, WORD, ALWAYS, 8, sizeof(VkBuffer), offsetof(args_vkCmdBindVertexBuffers2, bindingCount), 0},
    {offsetof(args_vkCmdBindVertexBuffers2, pOffsets), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDeviceSize), offsetof(args_vkCmdBindVertexBuffers2, bindingCount), 0},
    {offsetof(args_vkCmdBindVertexBuffers2, pSizes), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDeviceSize), offsetof(args_vkCmdBindVertexBuffers2, bindingCount), 0},
    {offsetof(args_vkCmdBindVertexBuffers2, pStrides), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkDeviceSize), offsetof(args_vkCmdBindVertexBuffers2, bindingCount), 0},
    {offsetof(args_vkCmdSetDepthTestEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthTestEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthWriteEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthWriteEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthCompareOp, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthCompareOp *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthBoundsTestEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthBoundsTestEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetStencilTestEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetStencilTestEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetStencilOp, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetStencilOp *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetRasterizerDiscardEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetRasterizerDiscardEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthBiasEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthBiasEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetPrimitiveRestartEnable, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetPrimitiveRestartEnable *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthClampEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthClampEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetPolygonModeEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetPolygonModeEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetRasterizationSamplesEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetRasterizationSamplesEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetSampleMaskEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetSampleMaskEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetSampleMaskEXT, pSampleMask), PLAIN, 0, MASKS, ALWAYS, 0, sizeof(VkSampleMask), offsetof(args_vkCmdSetSampleMaskEXT, samples), 0},
    {offsetof(args_vkCmdSetAlphaToCoverageEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetAlphaToCoverageEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetAlphaToOneEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetAlphaToOneEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetLogicOpEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetLogicOpEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetColorBlendEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetColorBlendEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetColorBlendEnableEXT, pColorBlendEnables), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkBool32), offsetof(args_vkCmdSetColorBlendEnableEXT, attachmentCount), 0},
    {offsetof(args_vkCmdSetColorBlendEquationEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetColorBlendEquationEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetColorBlendEquationEXT, pColorBlendEquations), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkColorBlendEquationEXT), offsetof(args_vkCmdSetColorBlendEquationEXT, attachmentCount), 0},
    {offsetof(args_vkCmdSetColorWriteMaskEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetColorWriteMaskEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetColorWriteMaskEXT, pColorWriteMasks), PLAIN, 0, WORD, ALWAYS, 0, sizeof(VkColorComponentFlags), offsetof(args_vkCmdSetColorWriteMaskEXT, attachmentCount), 0},
    {offsetof(args_vkCmdSetTessellationDomainOriginEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetTessellationDomainOriginEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetSampleLocationsEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetSampleLocationsEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetLineRasterizationModeEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetLineRasterizationModeEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetLineStippleEnableEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetLineStippleEnableEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetDepthClipNegativeOneToOneEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetDepthClipNegativeOneToOneEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetSampleLocationsEXT, commandBuffer), HANDLE, 0, ONE, ALWAYS, 5, sizeof(((args_vkCmdSetSampleLocationsEXT *)0)->commandBuffer) / 8, 0, 0},
    {offsetof(args_vkCmdSetSampleLocationsEXT, pSampleLocationsInfo), SHAPES, 0, ONE, ALWAYS, 119, sizeof(VkSampleLocationsInfoEXT), 0, 0},
    {offsetof(args_vkGetPhysicalDeviceMultisamplePropertiesEXT, physicalDevice), HANDLE, 0, ONE, ALWAYS, 1, sizeof(((args_vkGetPhysicalDeviceMultisamplePropertiesEXT *)0)->physicalDevice) / 8, 0, 0},
    {offsetof(args_vkGetPhysicalDeviceMultisamplePropertiesEXT, pMultisampleProperties), SHAPES, 1, ONE, ALWAYS, 120, sizeof(VkMultisamplePropertiesEXT), 0, 0},
    {offsetof(args_vkGetMemoryHostPointerPropertiesEXT, device), HANDLE, 0, ONE, ALWAYS, 2, sizeof(((args_vkGetMemoryHostPointerPropertiesEXT *)0)->device) / 8, 0, 0},
    {offsetof(args_vkGetMemoryHostPointerPropertiesEXT, pHostPointer), DROP, 0, ONE, ALWAYS, 0, 0, 0, 0},
    {offsetof(args_vkGetMemoryHostPointerPropertiesEXT, pMemoryHostPointerProperties), SHAPES, 1, ONE, ALWAYS, 121, sizeof(VkMemoryHostPointerPropertiesEXT), 0, 0},
};
/* First the structures, then the arguments of each function. */
static const struct shape shapes[] = {
    {VK_STRUCTURE_TYPE_APPLICATION_INFO, 0, 3, sizeof(VkApplicationInfo)}, /* VkApplicationInfo */
    {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, 3, 4, sizeof(VkInstanceCreateInfo)}, /* VkInstanceCreateInfo */
    {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, 7, 2, sizeof(VkDeviceQueueCreateInfo)}, /* VkDeviceQueueCreateInfo */
    {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, 9, 5, sizeof(VkDeviceCreateInfo)}, /* VkDeviceCreateInfo */
    {VK_STRUCTURE_TYPE_SUBMIT_INFO, 14, 5, sizeof(VkSubmitInfo)}, /* VkSubmitInfo */
    {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 19, 1, sizeof(VkMemoryAllocateInfo)}, /* VkMemoryAllocateInfo */
    {VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE, 20, 2, sizeof(VkMappedMemoryRange)}, /* VkMappedMemoryRange */
    {-1, 22, 1, sizeof(VkSparseMemoryBind)}, /* VkSparseMemoryBind */
    {-1, 23, 2, sizeof(VkSparseBufferMemoryBindInfo)}, /* VkSparseBufferMemoryBindInfo */
    {-1, 25, 2, sizeof(VkSparseImageOpaqueMemoryBindInfo)}, /* VkSparseImageOpaqueMemoryBindInfo */
    {-1, 27, 1, sizeof(VkSparseImageMemoryBind)}, /* VkSparseImageMemoryBind */
    {-1, 28, 2, sizeof(VkSparseImageMemoryBindInfo)}, /* VkSparseImageMemoryBindInfo */
    {VK_STRUCTURE_TYPE_BIND_SPARSE_INFO, 30, 6, sizeof(VkBindSparseInfo)}, /* VkBindSparseInfo */
    {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO, 36, 1, sizeof(VkFenceCreateInfo)}, /* VkFenceCreateInfo */
    {VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO, 37, 1, sizeof(VkSemaphoreCreateInfo)}, /* VkSemaphoreCreateInfo */
    {VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO, 38, 1, sizeof(VkQueryPoolCreateInfo)}, /* VkQueryPoolCreateInfo */
    {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 39, 2, sizeof(VkBufferCreateInfo)}, /* VkBufferCreateInfo */
    {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, 41, 2, sizeof(VkImageCreateInfo)}, /* VkImageCreateInfo */
    {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, 43, 2, sizeof(VkImageViewCreateInfo)}, /* VkImageViewCreateInfo */
    {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, 45, 1, sizeof(VkCommandPoolCreateInfo)}, /* VkCommandPoolCreateInfo */
    {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 46, 2, sizeof(VkCommandBufferAllocateInfo)}, /* VkCommandBufferAllocateInfo */
    {VK_STRUCTURE_TYPE_COMMAND_BUFFER_INHERITANCE_INFO, 48, 3, sizeof(VkCommandBufferInheritanceInfo)}, /* VkCommandBufferInheritanceInfo */
    {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, 51, 2, sizeof(VkCommandBufferBeginInfo)}, /* VkCommandBufferBeginInfo */
    {VK_STRUCTURE_TYPE_MEMORY_BARRIER, 53, 1, sizeof(VkMemoryBarrier)}, /* VkMemoryBarrier */
    {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, 54, 2, sizeof(VkBufferMemoryBarrier)}, /* VkBufferMemoryBarrier */
    {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, 56, 2, sizeof(VkImageMemoryBarrier)}, /* VkImageMemoryBarrier */
    {VK_STRUCTURE_TYPE_EVENT_CREATE_INFO, 58, 1, sizeof(VkEventCreateInfo)}, /* VkEventCreateInfo */
    {VK_STRUCTURE_TYPE_BUFFER_VIEW_CREATE_INFO, 59, 2, sizeof(VkBufferViewCreateInfo)}, /* VkBufferViewCreateInfo */
    {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 61, 2, sizeof(VkShaderModuleCreateInfo)}, /* VkShaderModuleCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_CACHE_CREATE_INFO, 63, 2, sizeof(VkPipelineCacheCreateInfo)}, /* VkPipelineCacheCreateInfo */
    {-1, 65, 2, sizeof(VkSpecializationInfo)}, /* VkSpecializationInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 67, 4, sizeof(VkPipelineShaderStageCreateInfo)}, /* VkPipelineShaderStageCreateInfo */
    {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, 71, 4, sizeof(VkComputePipelineCreateInfo)}, /* VkComputePipelineCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, 75, 3, sizeof(VkPipelineLayoutCreateInfo)}, /* VkPipelineLayoutCreateInfo */
    {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, 78, 1, sizeof(VkSamplerCreateInfo)}, /* VkSamplerCreateInfo */
    {-1, 79, 1, sizeof(VkDescriptorSetLayoutBinding)}, /* VkDescriptorSetLayoutBinding */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, 80, 2, sizeof(VkDescriptorSetLayoutCreateInfo)}, /* VkDescriptorSetLayoutCreateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, 82, 2, sizeof(VkDescriptorPoolCreateInfo)}, /* VkDescriptorPoolCreateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, 84, 3, sizeof(VkDescriptorSetAllocateInfo)}, /* VkDescriptorSetAllocateInfo */
    {-1, 87, 2, sizeof(VkDescriptorImageInfo)}, /* VkDescriptorImageInfo */
    {-1, 89, 1, sizeof(VkDescriptorBufferInfo)}, /* VkDescriptorBufferInfo */
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, 90, 5, sizeof(VkWriteDescriptorSet)}, /* VkWriteDescriptorSet */
    {VK_STRUCTURE_TYPE_COPY_DESCRIPTOR_SET, 95, 3, sizeof(VkCopyDescriptorSet)}, /* VkCopyDescriptorSet */
    {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, 98, 3, sizeof(VkPipelineVertexInputStateCreateInfo)}, /* VkPipelineVertexInputStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, 101, 1, sizeof(VkPipelineInputAssemblyStateCreateInfo)}, /* VkPipelineInputAssemblyStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_TESSELLATION_STATE_CREATE_INFO, 102, 1, sizeof(VkPipelineTessellationStateCreateInfo)}, /* VkPipelineTessellationStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, 103, 3, sizeof(VkPipelineViewportStateCreateInfo)}, /* VkPipelineViewportStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, 106, 1, sizeof(VkPipelineRasterizationStateCreateInfo)}, /* VkPipelineRasterizationStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, 107, 2, sizeof(VkPipelineMultisampleStateCreateInfo)}, /* VkPipelineMultisampleStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, 109, 1, sizeof(VkPipelineDepthStencilStateCreateInfo)}, /* VkPipelineDepthStencilStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, 110, 2, sizeof(VkPipelineColorBlendStateCreateInfo)}, /* VkPipelineColorBlendStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, 112, 2, sizeof(VkPipelineDynamicStateCreateInfo)}, /* VkPipelineDynamicStateCreateInfo */
    {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, 114, 14, sizeof(VkGraphicsPipelineCreateInfo)}, /* VkGraphicsPipelineCreateInfo */
    {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, 128, 3, sizeof(VkFramebufferCreateInfo)}, /* VkFramebufferCreateInfo */
    {-1, 131, 5, sizeof(VkSubpassDescription)}, /* VkSubpassDescription */
    {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, 136, 4, sizeof(VkRenderPassCreateInfo)}, /* VkRenderPassCreateInfo */
    {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, 140, 4, sizeof(VkRenderPassBeginInfo)}, /* VkRenderPassBeginInfo */
    {VK_STRUCTURE_TYPE_BIND_BUFFER_MEMORY_INFO, 144, 3, sizeof(VkBindBufferMemoryInfo)}, /* VkBindBufferMemoryInfo */
    {VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_INFO, 147, 3, sizeof(VkBindImageMemoryInfo)}, /* VkBindImageMemoryInfo */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_GROUP_PROPERTIES, 150, 2, sizeof(VkPhysicalDeviceGroupProperties)}, /* VkPhysicalDeviceGroupProperties */
    {VK_STRUCTURE_TYPE_IMAGE_MEMORY_REQUIREMENTS_INFO_2, 152, 2, sizeof(VkImageMemoryRequirementsInfo2)}, /* VkImageMemoryRequirementsInfo2 */
    {VK_STRUCTURE_TYPE_MEMORY_REQUIREMENTS_2, 154, 1, sizeof(VkMemoryRequirements2)}, /* VkMemoryRequirements2 */
    {VK_STRUCTURE_TYPE_BUFFER_MEMORY_REQUIREMENTS_INFO_2, 155, 2, sizeof(VkBufferMemoryRequirementsInfo2)}, /* VkBufferMemoryRequirementsInfo2 */
    {VK_STRUCTURE_TYPE_IMAGE_SPARSE_MEMORY_REQUIREMENTS_INFO_2, 157, 2, sizeof(VkImageSparseMemoryRequirementsInfo2)}, /* VkImageSparseMemoryRequirementsInfo2 */
    {VK_STRUCTURE_TYPE_SPARSE_IMAGE_MEMORY_REQUIREMENTS_2, 159, 1, sizeof(VkSparseImageMemoryRequirements2)}, /* VkSparseImageMemoryRequirements2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, 160, 1, sizeof(VkPhysicalDeviceFeatures2)}, /* VkPhysicalDeviceFeatures2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, 161, 1, sizeof(VkPhysicalDeviceProperties2)}, /* VkPhysicalDeviceProperties2 */
    {VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_2, 162, 1, sizeof(VkFormatProperties2)}, /* VkFormatProperties2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2, 163, 1, sizeof(VkPhysicalDeviceImageFormatInfo2)}, /* VkPhysicalDeviceImageFormatInfo2 */
    {VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2, 164, 1, sizeof(VkImageFormatProperties2)}, /* VkImageFormatProperties2 */
    {VK_STRUCTURE_TYPE_QUEUE_FAMILY_PROPERTIES_2, 165, 1, sizeof(VkQueueFamilyProperties2)}, /* VkQueueFamilyProperties2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2, 166, 1, sizeof(VkPhysicalDeviceMemoryProperties2)}, /* VkPhysicalDeviceMemoryProperties2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SPARSE_IMAGE_FORMAT_INFO_2, 167, 1, sizeof(VkPhysicalDeviceSparseImageFormatInfo2)}, /* VkPhysicalDeviceSparseImageFormatInfo2 */
    {VK_STRUCTURE_TYPE_SPARSE_IMAGE_FORMAT_PROPERTIES_2, 168, 1, sizeof(VkSparseImageFormatProperties2)}, /* VkSparseImageFormatProperties2 */
    {VK_STRUCTURE_TYPE_DEVICE_QUEUE_INFO_2, 169, 1, sizeof(VkDeviceQueueInfo2)}, /* VkDeviceQueueInfo2 */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_BUFFER_INFO, 170, 1, sizeof(VkPhysicalDeviceExternalBufferInfo)}, /* VkPhysicalDeviceExternalBufferInfo */
    {VK_STRUCTURE_TYPE_EXTERNAL_BUFFER_PROPERTIES, 171, 1, sizeof(VkExternalBufferProperties)}, /* VkExternalBufferProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_FENCE_INFO, 172, 1, sizeof(VkPhysicalDeviceExternalFenceInfo)}, /* VkPhysicalDeviceExternalFenceInfo */
    {VK_STRUCTURE_TYPE_EXTERNAL_FENCE_PROPERTIES, 173, 1, sizeof(VkExternalFenceProperties)}, /* VkExternalFenceProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_SEMAPHORE_INFO, 174, 1, sizeof(VkPhysicalDeviceExternalSemaphoreInfo)}, /* VkPhysicalDeviceExternalSemaphoreInfo */
    {VK_STRUCTURE_TYPE_EXTERNAL_SEMAPHORE_PROPERTIES, 175, 1, sizeof(VkExternalSemaphoreProperties)}, /* VkExternalSemaphoreProperties */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_UPDATE_TEMPLATE_CREATE_INFO, 176, 4, sizeof(VkDescriptorUpdateTemplateCreateInfo)}, /* VkDescriptorUpdateTemplateCreateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_SUPPORT, 180, 1, sizeof(VkDescriptorSetLayoutSupport)}, /* VkDescriptorSetLayoutSupport */
    {VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_CREATE_INFO, 181, 1, sizeof(VkSamplerYcbcrConversionCreateInfo)}, /* VkSamplerYcbcrConversionCreateInfo */
    {VK_STRUCTURE_TYPE_SEMAPHORE_WAIT_INFO, 182, 3, sizeof(VkSemaphoreWaitInfo)}, /* VkSemaphoreWaitInfo */
    {VK_STRUCTURE_TYPE_SEMAPHORE_SIGNAL_INFO, 185, 2, sizeof(VkSemaphoreSignalInfo)}, /* VkSemaphoreSignalInfo */
    {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, 187, 2, sizeof(VkBufferDeviceAddressInfo)}, /* VkBufferDeviceAddressInfo */
    {VK_STRUCTURE_TYPE_DEVICE_MEMORY_OPAQUE_CAPTURE_ADDRESS_INFO, 189, 2, sizeof(VkDeviceMemoryOpaqueCaptureAddressInfo)}, /* VkDeviceMemoryOpaqueCaptureAddressInfo */
    {VK_STRUCTURE_TYPE_ATTACHMENT_DESCRIPTION_2, 191, 1, sizeof(VkAttachmentDescription2)}, /* VkAttachmentDescription2 */
    {VK_STRUCTURE_TYPE_ATTACHMENT_REFERENCE_2, 192, 1, sizeof(VkAttachmentReference2)}, /* VkAttachmentReference2 */
    {VK_STRUCTURE_TYPE_SUBPASS_DESCRIPTION_2, 193, 6, sizeof(VkSubpassDescription2)}, /* VkSubpassDescription2 */
    {VK_STRUCTURE_TYPE_SUBPASS_DEPENDENCY_2, 199, 1, sizeof(VkSubpassDependency2)}, /* VkSubpassDependency2 */
    {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO_2, 200, 5, sizeof(VkRenderPassCreateInfo2)}, /* VkRenderPassCreateInfo2 */
    {VK_STRUCTURE_TYPE_SUBPASS_BEGIN_INFO, 205, 1, sizeof(VkSubpassBeginInfo)}, /* VkSubpassBeginInfo */
    {VK_STRUCTURE_TYPE_SUBPASS_END_INFO, 206, 1, sizeof(VkSubpassEndInfo)}, /* VkSubpassEndInfo */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TOOL_PROPERTIES, 207, 1, sizeof(VkPhysicalDeviceToolProperties)}, /* VkPhysicalDeviceToolProperties */
    {VK_STRUCTURE_TYPE_PRIVATE_DATA_SLOT_CREATE_INFO, 208, 1, sizeof(VkPrivateDataSlotCreateInfo)}, /* VkPrivateDataSlotCreateInfo */
    {VK_STRUCTURE_TYPE_MEMORY_BARRIER_2, 209, 1, sizeof(VkMemoryBarrier2)}, /* VkMemoryBarrier2 */
    {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER_2, 210, 2, sizeof(VkBufferMemoryBarrier2)}, /* VkBufferMemoryBarrier2 */
    {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER_2, 212, 2, sizeof(VkImageMemoryBarrier2)}, /* VkImageMemoryBarrier2 */
    {VK_STRUCTURE_TYPE_DEPENDENCY_INFO, 214, 4, sizeof(VkDependencyInfo)}, /* VkDependencyInfo */
    {VK_STRUCTURE_TYPE_SEMAPHORE_SUBMIT_INFO, 218, 2, sizeof(VkSemaphoreSubmitInfo)}, /* VkSemaphoreSubmitInfo */
    {VK_STRUCTURE_TYPE_COMMAND_BUFFER_SUBMIT_INFO, 220, 2, sizeof(VkCommandBufferSubmitInfo)}, /* VkCommandBufferSubmitInfo */
    {VK_STRUCTURE_TYPE_SUBMIT_INFO_2, 222, 4, sizeof(VkSubmitInfo2)}, /* VkSubmitInfo2 */
    {VK_STRUCTURE_TYPE_BUFFER_COPY_2, 226, 1, sizeof(VkBufferCopy2)}, /* VkBufferCopy2 */
    {VK_STRUCTURE_TYPE_COPY_BUFFER_INFO_2, 227, 4, sizeof(VkCopyBufferInfo2)}, /* VkCopyBufferInfo2 */
    {VK_STRUCTURE_TYPE_IMAGE_COPY_2, 231, 1, sizeof(VkImageCopy2)}, /* VkImageCopy2 */
    {VK_STRUCTURE_TYPE_COPY_IMAGE_INFO_2, 232, 4, sizeof(VkCopyImageInfo2)}, /* VkCopyImageInfo2 */
    {VK_STRUCTURE_TYPE_BUFFER_IMAGE_COPY_2, 236, 1, sizeof(VkBufferImageCopy2)}, /* VkBufferImageCopy2 */
    {VK_STRUCTURE_TYPE_COPY_BUFFER_TO_IMAGE_INFO_2, 237, 4, sizeof(VkCopyBufferToImageInfo2)}, /* VkCopyBufferToImageInfo2 */
    {VK_STRUCTURE_TYPE_COPY_IMAGE_TO_BUFFER_INFO_2, 241, 4, sizeof(VkCopyImageToBufferInfo2)}, /* VkCopyImageToBufferInfo2 */
    {VK_STRUCTURE_TYPE_DEVICE_BUFFER_MEMORY_REQUIREMENTS, 245, 2, sizeof(VkDeviceBufferMemoryRequirements)}, /* VkDeviceBufferMemoryRequirements */
    {VK_STRUCTURE_TYPE_DEVICE_IMAGE_MEMORY_REQUIREMENTS, 247, 2, sizeof(VkDeviceImageMemoryRequirements)}, /* VkDeviceImageMemoryRequirements */
    {VK_STRUCTURE_TYPE_IMAGE_BLIT_2, 249, 1, sizeof(VkImageBlit2)}, /* VkImageBlit2 */
    {VK_STRUCTURE_TYPE_BLIT_IMAGE_INFO_2, 250, 4, sizeof(VkBlitImageInfo2)}, /* VkBlitImageInfo2 */
    {VK_STRUCTURE_TYPE_IMAGE_RESOLVE_2, 254, 1, sizeof(VkImageResolve2)}, /* VkImageResolve2 */
    {VK_STRUCTURE_TYPE_RESOLVE_IMAGE_INFO_2, 255, 4, sizeof(VkResolveImageInfo2)}, /* VkResolveImageInfo2 */
    {VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, 259, 3, sizeof(VkRenderingAttachmentInfo)}, /* VkRenderingAttachmentInfo */
    {VK_STRUCTURE_TYPE_RENDERING_INFO, 262, 4, sizeof(VkRenderingInfo)}, /* VkRenderingInfo */
    {VK_STRUCTURE_TYPE_SAMPLE_LOCATIONS_INFO_EXT, 266, 2, sizeof(VkSampleLocationsInfoEXT)}, /* VkSampleLocationsInfoEXT */
    {VK_STRUCTURE_TYPE_MULTISAMPLE_PROPERTIES_EXT, 268, 1, sizeof(VkMultisamplePropertiesEXT)}, /* VkMultisamplePropertiesEXT */
    {VK_STRUCTURE_TYPE_MEMORY_HOST_POINTER_PROPERTIES_EXT, 269, 1, sizeof(VkMemoryHostPointerPropertiesEXT)}, /* VkMemoryHostPointerPropertiesEXT */
    {VK_STRUCTURE_TYPE_ACQUIRE_NEXT_IMAGE_INFO_KHR, 270, 4, sizeof(VkAcquireNextImageInfoKHR)}, /* VkAcquireNextImageInfoKHR */
    {VK_STRUCTURE_TYPE_ATTACHMENT_DESCRIPTION_STENCIL_LAYOUT, 274, 1, sizeof(VkAttachmentDescriptionStencilLayout)}, /* VkAttachmentDescriptionStencilLayout */
    {VK_STRUCTURE_TYPE_ATTACHMENT_REFERENCE_STENCIL_LAYOUT, 275, 1, sizeof(VkAttachmentReferenceStencilLayout)}, /* VkAttachmentReferenceStencilLayout */
    {-1, 276, 1, sizeof(VkAttachmentSampleLocationsEXT)}, /* VkAttachmentSampleLocationsEXT */
    {-1, 277, 1, sizeof(VkBaseInStructure)}, /* VkBaseInStructure */
    {-1, 278, 1, sizeof(VkBaseOutStructure)}, /* VkBaseOutStructure */
    {VK_STRUCTURE_TYPE_BIND_BUFFER_MEMORY_DEVICE_GROUP_INFO, 279, 2, sizeof(VkBindBufferMemoryDeviceGroupInfo)}, /* VkBindBufferMemoryDeviceGroupInfo */
    {VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_DEVICE_GROUP_INFO, 281, 3, sizeof(VkBindImageMemoryDeviceGroupInfo)}, /* VkBindImageMemoryDeviceGroupInfo */
    {VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR, 284, 2, sizeof(VkBindImageMemorySwapchainInfoKHR)}, /* VkBindImageMemorySwapchainInfoKHR */
    {VK_STRUCTURE_TYPE_BIND_IMAGE_PLANE_MEMORY_INFO, 286, 1, sizeof(VkBindImagePlaneMemoryInfo)}, /* VkBindImagePlaneMemoryInfo */
    {VK_STRUCTURE_TYPE_BUFFER_OPAQUE_CAPTURE_ADDRESS_CREATE_INFO, 287, 1, sizeof(VkBufferOpaqueCaptureAddressCreateInfo)}, /* VkBufferOpaqueCaptureAddressCreateInfo */
    {VK_STRUCTURE_TYPE_COMMAND_BUFFER_INHERITANCE_RENDERING_INFO, 288, 2, sizeof(VkCommandBufferInheritanceRenderingInfo)}, /* VkCommandBufferInheritanceRenderingInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_INLINE_UNIFORM_BLOCK_CREATE_INFO, 290, 1, sizeof(VkDescriptorPoolInlineUniformBlockCreateInfo)}, /* VkDescriptorPoolInlineUniformBlockCreateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, 291, 2, sizeof(VkDescriptorSetLayoutBindingFlagsCreateInfo)}, /* VkDescriptorSetLayoutBindingFlagsCreateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_VARIABLE_DESCRIPTOR_COUNT_ALLOCATE_INFO, 293, 2, sizeof(VkDescriptorSetVariableDescriptorCountAllocateInfo)}, /* VkDescriptorSetVariableDescriptorCountAllocateInfo */
    {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_VARIABLE_DESCRIPTOR_COUNT_LAYOUT_SUPPORT, 295, 1, sizeof(VkDescriptorSetVariableDescriptorCountLayoutSupport)}, /* VkDescriptorSetVariableDescriptorCountLayoutSupport */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_BIND_SPARSE_INFO, 296, 1, sizeof(VkDeviceGroupBindSparseInfo)}, /* VkDeviceGroupBindSparseInfo */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_COMMAND_BUFFER_BEGIN_INFO, 297, 1, sizeof(VkDeviceGroupCommandBufferBeginInfo)}, /* VkDeviceGroupCommandBufferBeginInfo */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_DEVICE_CREATE_INFO, 298, 2, sizeof(VkDeviceGroupDeviceCreateInfo)}, /* VkDeviceGroupDeviceCreateInfo */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_PRESENT_CAPABILITIES_KHR, 300, 1, sizeof(VkDeviceGroupPresentCapabilitiesKHR)}, /* VkDeviceGroupPresentCapabilitiesKHR */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_PRESENT_INFO_KHR, 301, 2, sizeof(VkDeviceGroupPresentInfoKHR)}, /* VkDeviceGroupPresentInfoKHR */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_RENDER_PASS_BEGIN_INFO, 303, 2, sizeof(VkDeviceGroupRenderPassBeginInfo)}, /* VkDeviceGroupRenderPassBeginInfo */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_SUBMIT_INFO, 305, 4, sizeof(VkDeviceGroupSubmitInfo)}, /* VkDeviceGroupSubmitInfo */
    {VK_STRUCTURE_TYPE_DEVICE_GROUP_SWAPCHAIN_CREATE_INFO_KHR, 309, 1, sizeof(VkDeviceGroupSwapchainCreateInfoKHR)}, /* VkDeviceGroupSwapchainCreateInfoKHR */
    {VK_STRUCTURE_TYPE_DEVICE_PRIVATE_DATA_CREATE_INFO, 310, 1, sizeof(VkDevicePrivateDataCreateInfo)}, /* VkDevicePrivateDataCreateInfo */
    {VK_STRUCTURE_TYPE_EXPORT_FENCE_CREATE_INFO, 311, 1, sizeof(VkExportFenceCreateInfo)}, /* VkExportFenceCreateInfo */
    {VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, 312, 1, sizeof(VkExportMemoryAllocateInfo)}, /* VkExportMemoryAllocateInfo */
    {VK_STRUCTURE_TYPE_EXPORT_SEMAPHORE_CREATE_INFO, 313, 1, sizeof(VkExportSemaphoreCreateInfo)}, /* VkExportSemaphoreCreateInfo */
    {VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES, 314, 1, sizeof(VkExternalImageFormatProperties)}, /* VkExternalImageFormatProperties */
    {VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO, 315, 1, sizeof(VkExternalMemoryBufferCreateInfo)}, /* VkExternalMemoryBufferCreateInfo */
    {VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO, 316, 1, sizeof(VkExternalMemoryImageCreateInfo)}, /* VkExternalMemoryImageCreateInfo */
    {VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_3, 317, 1, sizeof(VkFormatProperties3)}, /* VkFormatProperties3 */
    {VK_STRUCTURE_TYPE_FRAMEBUFFER_ATTACHMENT_IMAGE_INFO, 318, 2, sizeof(VkFramebufferAttachmentImageInfo)}, /* VkFramebufferAttachmentImageInfo */
    {VK_STRUCTURE_TYPE_FRAMEBUFFER_ATTACHMENTS_CREATE_INFO, 320, 2, sizeof(VkFramebufferAttachmentsCreateInfo)}, /* VkFramebufferAttachmentsCreateInfo */
    {VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO, 322, 2, sizeof(VkImageFormatListCreateInfo)}, /* VkImageFormatListCreateInfo */
    {VK_STRUCTURE_TYPE_IMAGE_PLANE_MEMORY_REQUIREMENTS_INFO, 324, 1, sizeof(VkImagePlaneMemoryRequirementsInfo)}, /* VkImagePlaneMemoryRequirementsInfo */
    {VK_STRUCTURE_TYPE_IMAGE_STENCIL_USAGE_CREATE_INFO, 325, 1, sizeof(VkImageStencilUsageCreateInfo)}, /* VkImageStencilUsageCreateInfo */
    {VK_STRUCTURE_TYPE_IMAGE_SWAPCHAIN_CREATE_INFO_KHR, 326, 2, sizeof(VkImageSwapchainCreateInfoKHR)}, /* VkImageSwapchainCreateInfoKHR */
    {VK_STRUCTURE_TYPE_IMAGE_VIEW_USAGE_CREATE_INFO, 328, 1, sizeof(VkImageViewUsageCreateInfo)}, /* VkImageViewUsageCreateInfo */
    {VK_STRUCTURE_TYPE_IMPORT_MEMORY_HOST_POINTER_INFO_EXT, 329, 2, sizeof(VkImportMemoryHostPointerInfoEXT)}, /* VkImportMemoryHostPointerInfoEXT */
    {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, 331, 1, sizeof(VkMemoryAllocateFlagsInfo)}, /* VkMemoryAllocateFlagsInfo */
    {VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, 332, 3, sizeof(VkMemoryDedicatedAllocateInfo)}, /* VkMemoryDedicatedAllocateInfo */
    {VK_STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS, 335, 1, sizeof(VkMemoryDedicatedRequirements)}, /* VkMemoryDedicatedRequirements */
    {VK_STRUCTURE_TYPE_MEMORY_OPAQUE_CAPTURE_ADDRESS_ALLOCATE_INFO, 336, 1, sizeof(VkMemoryOpaqueCaptureAddressAllocateInfo)}, /* VkMemoryOpaqueCaptureAddressAllocateInfo */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES, 337, 1, sizeof(VkPhysicalDevice16BitStorageFeatures)}, /* VkPhysicalDevice16BitStorageFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_8BIT_STORAGE_FEATURES, 338, 1, sizeof(VkPhysicalDevice8BitStorageFeatures)}, /* VkPhysicalDevice8BitStorageFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES, 339, 1, sizeof(VkPhysicalDeviceBufferDeviceAddressFeatures)}, /* VkPhysicalDeviceBufferDeviceAddressFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_CONTROL_FEATURES_EXT, 340, 1, sizeof(VkPhysicalDeviceDepthClipControlFeaturesEXT)}, /* VkPhysicalDeviceDepthClipControlFeaturesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_STENCIL_RESOLVE_PROPERTIES, 341, 1, sizeof(VkPhysicalDeviceDepthStencilResolveProperties)}, /* VkPhysicalDeviceDepthStencilResolveProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DESCRIPTOR_INDEXING_FEATURES, 342, 1, sizeof(VkPhysicalDeviceDescriptorIndexingFeatures)}, /* VkPhysicalDeviceDescriptorIndexingFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DESCRIPTOR_INDEXING_PROPERTIES, 343, 1, sizeof(VkPhysicalDeviceDescriptorIndexingProperties)}, /* VkPhysicalDeviceDescriptorIndexingProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES, 344, 1, sizeof(VkPhysicalDeviceDriverProperties)}, /* VkPhysicalDeviceDriverProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, 345, 1, sizeof(VkPhysicalDeviceDynamicRenderingFeatures)}, /* VkPhysicalDeviceDynamicRenderingFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_FEATURES_EXT, 346, 1, sizeof(VkPhysicalDeviceExtendedDynamicState3FeaturesEXT)}, /* VkPhysicalDeviceExtendedDynamicState3FeaturesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_PROPERTIES_EXT, 347, 1, sizeof(VkPhysicalDeviceExtendedDynamicState3PropertiesEXT)}, /* VkPhysicalDeviceExtendedDynamicState3PropertiesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO, 348, 1, sizeof(VkPhysicalDeviceExternalImageFormatInfo)}, /* VkPhysicalDeviceExternalImageFormatInfo */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_MEMORY_HOST_PROPERTIES_EXT, 349, 1, sizeof(VkPhysicalDeviceExternalMemoryHostPropertiesEXT)}, /* VkPhysicalDeviceExternalMemoryHostPropertiesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FLOAT_CONTROLS_PROPERTIES, 350, 1, sizeof(VkPhysicalDeviceFloatControlsProperties)}, /* VkPhysicalDeviceFloatControlsProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FRAGMENT_SHADER_BARYCENTRIC_FEATURES_KHR, 351, 1, sizeof(VkPhysicalDeviceFragmentShaderBarycentricFeaturesKHR)}, /* VkPhysicalDeviceFragmentShaderBarycentricFeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FRAGMENT_SHADER_INTERLOCK_FEATURES_EXT, 352, 1, sizeof(VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT)}, /* VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_HOST_QUERY_RESET_FEATURES, 353, 1, sizeof(VkPhysicalDeviceHostQueryResetFeatures)}, /* VkPhysicalDeviceHostQueryResetFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES, 354, 1, sizeof(VkPhysicalDeviceIDProperties)}, /* VkPhysicalDeviceIDProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_2D_VIEW_OF_3D_FEATURES_EXT, 355, 1, sizeof(VkPhysicalDeviceImage2DViewOf3DFeaturesEXT)}, /* VkPhysicalDeviceImage2DViewOf3DFeaturesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_ROBUSTNESS_FEATURES, 356, 1, sizeof(VkPhysicalDeviceImageRobustnessFeatures)}, /* VkPhysicalDeviceImageRobustnessFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGELESS_FRAMEBUFFER_FEATURES, 357, 1, sizeof(VkPhysicalDeviceImagelessFramebufferFeatures)}, /* VkPhysicalDeviceImagelessFramebufferFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES, 358, 1, sizeof(VkPhysicalDeviceIndexTypeUint8Features)}, /* VkPhysicalDeviceIndexTypeUint8Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INLINE_UNIFORM_BLOCK_FEATURES, 359, 1, sizeof(VkPhysicalDeviceInlineUniformBlockFeatures)}, /* VkPhysicalDeviceInlineUniformBlockFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INLINE_UNIFORM_BLOCK_PROPERTIES, 360, 1, sizeof(VkPhysicalDeviceInlineUniformBlockProperties)}, /* VkPhysicalDeviceInlineUniformBlockProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES, 361, 1, sizeof(VkPhysicalDeviceLineRasterizationFeatures)}, /* VkPhysicalDeviceLineRasterizationFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES, 362, 1, sizeof(VkPhysicalDeviceLineRasterizationProperties)}, /* VkPhysicalDeviceLineRasterizationProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES, 363, 1, sizeof(VkPhysicalDeviceMaintenance3Properties)}, /* VkPhysicalDeviceMaintenance3Properties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_FEATURES, 364, 1, sizeof(VkPhysicalDeviceMaintenance4Features)}, /* VkPhysicalDeviceMaintenance4Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_PROPERTIES, 365, 1, sizeof(VkPhysicalDeviceMaintenance4Properties)}, /* VkPhysicalDeviceMaintenance4Properties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES_EXT, 366, 1, sizeof(VkPhysicalDeviceMemoryBudgetPropertiesEXT)}, /* VkPhysicalDeviceMemoryBudgetPropertiesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_FEATURES, 367, 1, sizeof(VkPhysicalDeviceMultiviewFeatures)}, /* VkPhysicalDeviceMultiviewFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_PROPERTIES, 368, 1, sizeof(VkPhysicalDeviceMultiviewProperties)}, /* VkPhysicalDeviceMultiviewProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_CREATION_CACHE_CONTROL_FEATURES, 369, 1, sizeof(VkPhysicalDevicePipelineCreationCacheControlFeatures)}, /* VkPhysicalDevicePipelineCreationCacheControlFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_POINT_CLIPPING_PROPERTIES, 370, 1, sizeof(VkPhysicalDevicePointClippingProperties)}, /* VkPhysicalDevicePointClippingProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PORTABILITY_SUBSET_FEATURES_KHR, 371, 1, sizeof(VkPhysicalDevicePortabilitySubsetFeaturesKHR)}, /* VkPhysicalDevicePortabilitySubsetFeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PORTABILITY_SUBSET_PROPERTIES_KHR, 372, 1, sizeof(VkPhysicalDevicePortabilitySubsetPropertiesKHR)}, /* VkPhysicalDevicePortabilitySubsetPropertiesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PRIVATE_DATA_FEATURES, 373, 1, sizeof(VkPhysicalDevicePrivateDataFeatures)}, /* VkPhysicalDevicePrivateDataFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_FEATURES, 374, 1, sizeof(VkPhysicalDeviceProtectedMemoryFeatures)}, /* VkPhysicalDeviceProtectedMemoryFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_PROPERTIES, 375, 1, sizeof(VkPhysicalDeviceProtectedMemoryProperties)}, /* VkPhysicalDeviceProtectedMemoryProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_KHR, 376, 1, sizeof(VkPhysicalDeviceRobustness2FeaturesKHR)}, /* VkPhysicalDeviceRobustness2FeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_PROPERTIES_KHR, 377, 1, sizeof(VkPhysicalDeviceRobustness2PropertiesKHR)}, /* VkPhysicalDeviceRobustness2PropertiesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLE_LOCATIONS_PROPERTIES_EXT, 378, 1, sizeof(VkPhysicalDeviceSampleLocationsPropertiesEXT)}, /* VkPhysicalDeviceSampleLocationsPropertiesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLER_FILTER_MINMAX_PROPERTIES, 379, 1, sizeof(VkPhysicalDeviceSamplerFilterMinmaxProperties)}, /* VkPhysicalDeviceSamplerFilterMinmaxProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES, 380, 1, sizeof(VkPhysicalDeviceSamplerYcbcrConversionFeatures)}, /* VkPhysicalDeviceSamplerYcbcrConversionFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SCALAR_BLOCK_LAYOUT_FEATURES, 381, 1, sizeof(VkPhysicalDeviceScalarBlockLayoutFeatures)}, /* VkPhysicalDeviceScalarBlockLayoutFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SEPARATE_DEPTH_STENCIL_LAYOUTS_FEATURES, 382, 1, sizeof(VkPhysicalDeviceSeparateDepthStencilLayoutsFeatures)}, /* VkPhysicalDeviceSeparateDepthStencilLayoutsFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_ATOMIC_FLOAT_FEATURES_EXT, 383, 1, sizeof(VkPhysicalDeviceShaderAtomicFloatFeaturesEXT)}, /* VkPhysicalDeviceShaderAtomicFloatFeaturesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_ATOMIC_INT64_FEATURES, 384, 1, sizeof(VkPhysicalDeviceShaderAtomicInt64Features)}, /* VkPhysicalDeviceShaderAtomicInt64Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DEMOTE_TO_HELPER_INVOCATION_FEATURES, 385, 1, sizeof(VkPhysicalDeviceShaderDemoteToHelperInvocationFeatures)}, /* VkPhysicalDeviceShaderDemoteToHelperInvocationFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES, 386, 1, sizeof(VkPhysicalDeviceShaderDrawParametersFeatures)}, /* VkPhysicalDeviceShaderDrawParametersFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_EXPECT_ASSUME_FEATURES, 387, 1, sizeof(VkPhysicalDeviceShaderExpectAssumeFeatures)}, /* VkPhysicalDeviceShaderExpectAssumeFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES, 388, 1, sizeof(VkPhysicalDeviceShaderFloat16Int8Features)}, /* VkPhysicalDeviceShaderFloat16Int8Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT_CONTROLS_2_FEATURES, 389, 1, sizeof(VkPhysicalDeviceShaderFloatControls2Features)}, /* VkPhysicalDeviceShaderFloatControls2Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_INTEGER_DOT_PRODUCT_FEATURES, 390, 1, sizeof(VkPhysicalDeviceShaderIntegerDotProductFeatures)}, /* VkPhysicalDeviceShaderIntegerDotProductFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_INTEGER_DOT_PRODUCT_PROPERTIES, 391, 1, sizeof(VkPhysicalDeviceShaderIntegerDotProductProperties)}, /* VkPhysicalDeviceShaderIntegerDotProductProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_MAXIMAL_RECONVERGENCE_FEATURES_KHR, 392, 1, sizeof(VkPhysicalDeviceShaderMaximalReconvergenceFeaturesKHR)}, /* VkPhysicalDeviceShaderMaximalReconvergenceFeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_RELAXED_EXTENDED_INSTRUCTION_FEATURES_KHR, 393, 1, sizeof(VkPhysicalDeviceShaderRelaxedExtendedInstructionFeaturesKHR)}, /* VkPhysicalDeviceShaderRelaxedExtendedInstructionFeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_SUBGROUP_EXTENDED_TYPES_FEATURES, 394, 1, sizeof(VkPhysicalDeviceShaderSubgroupExtendedTypesFeatures)}, /* VkPhysicalDeviceShaderSubgroupExtendedTypesFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_SUBGROUP_ROTATE_FEATURES, 395, 1, sizeof(VkPhysicalDeviceShaderSubgroupRotateFeatures)}, /* VkPhysicalDeviceShaderSubgroupRotateFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_SUBGROUP_UNIFORM_CONTROL_FLOW_FEATURES_KHR, 396, 1, sizeof(VkPhysicalDeviceShaderSubgroupUniformControlFlowFeaturesKHR)}, /* VkPhysicalDeviceShaderSubgroupUniformControlFlowFeaturesKHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_TERMINATE_INVOCATION_FEATURES, 397, 1, sizeof(VkPhysicalDeviceShaderTerminateInvocationFeatures)}, /* VkPhysicalDeviceShaderTerminateInvocationFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES, 398, 1, sizeof(VkPhysicalDeviceSubgroupProperties)}, /* VkPhysicalDeviceSubgroupProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_FEATURES, 399, 1, sizeof(VkPhysicalDeviceSubgroupSizeControlFeatures)}, /* VkPhysicalDeviceSubgroupSizeControlFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_PROPERTIES, 400, 1, sizeof(VkPhysicalDeviceSubgroupSizeControlProperties)}, /* VkPhysicalDeviceSubgroupSizeControlProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SURFACE_INFO_2_KHR, 401, 2, sizeof(VkPhysicalDeviceSurfaceInfo2KHR)}, /* VkPhysicalDeviceSurfaceInfo2KHR */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SYNCHRONIZATION_2_FEATURES, 403, 1, sizeof(VkPhysicalDeviceSynchronization2Features)}, /* VkPhysicalDeviceSynchronization2Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TEXEL_BUFFER_ALIGNMENT_PROPERTIES, 404, 1, sizeof(VkPhysicalDeviceTexelBufferAlignmentProperties)}, /* VkPhysicalDeviceTexelBufferAlignmentProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TEXTURE_COMPRESSION_ASTC_HDR_FEATURES, 405, 1, sizeof(VkPhysicalDeviceTextureCompressionASTCHDRFeatures)}, /* VkPhysicalDeviceTextureCompressionASTCHDRFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES, 406, 1, sizeof(VkPhysicalDeviceTimelineSemaphoreFeatures)}, /* VkPhysicalDeviceTimelineSemaphoreFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_PROPERTIES, 407, 1, sizeof(VkPhysicalDeviceTimelineSemaphoreProperties)}, /* VkPhysicalDeviceTimelineSemaphoreProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFORM_BUFFER_STANDARD_LAYOUT_FEATURES, 408, 1, sizeof(VkPhysicalDeviceUniformBufferStandardLayoutFeatures)}, /* VkPhysicalDeviceUniformBufferStandardLayoutFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VARIABLE_POINTERS_FEATURES, 409, 1, sizeof(VkPhysicalDeviceVariablePointersFeatures)}, /* VkPhysicalDeviceVariablePointersFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES, 410, 1, sizeof(VkPhysicalDeviceVertexAttributeDivisorFeatures)}, /* VkPhysicalDeviceVertexAttributeDivisorFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_PROPERTIES_EXT, 411, 1, sizeof(VkPhysicalDeviceVertexAttributeDivisorPropertiesEXT)}, /* VkPhysicalDeviceVertexAttributeDivisorPropertiesEXT */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_PROPERTIES, 412, 1, sizeof(VkPhysicalDeviceVertexAttributeDivisorProperties)}, /* VkPhysicalDeviceVertexAttributeDivisorProperties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES, 413, 1, sizeof(VkPhysicalDeviceVulkan11Features)}, /* VkPhysicalDeviceVulkan11Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_PROPERTIES, 414, 1, sizeof(VkPhysicalDeviceVulkan11Properties)}, /* VkPhysicalDeviceVulkan11Properties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, 415, 1, sizeof(VkPhysicalDeviceVulkan12Features)}, /* VkPhysicalDeviceVulkan12Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_PROPERTIES, 416, 1, sizeof(VkPhysicalDeviceVulkan12Properties)}, /* VkPhysicalDeviceVulkan12Properties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES, 417, 1, sizeof(VkPhysicalDeviceVulkan13Features)}, /* VkPhysicalDeviceVulkan13Features */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_PROPERTIES, 418, 1, sizeof(VkPhysicalDeviceVulkan13Properties)}, /* VkPhysicalDeviceVulkan13Properties */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_MEMORY_MODEL_FEATURES, 419, 1, sizeof(VkPhysicalDeviceVulkanMemoryModelFeatures)}, /* VkPhysicalDeviceVulkanMemoryModelFeatures */
    {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ZERO_INITIALIZE_WORKGROUP_MEMORY_FEATURES, 420, 1, sizeof(VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures)}, /* VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures */
    {VK_STRUCTURE_TYPE_PIPELINE_CREATION_FEEDBACK_CREATE_INFO, 421, 3, sizeof(VkPipelineCreationFeedbackCreateInfo)}, /* VkPipelineCreationFeedbackCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO, 424, 1, sizeof(VkPipelineRasterizationLineStateCreateInfo)}, /* VkPipelineRasterizationLineStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, 425, 2, sizeof(VkPipelineRenderingCreateInfo)}, /* VkPipelineRenderingCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_SAMPLE_LOCATIONS_STATE_CREATE_INFO_EXT, 427, 2, sizeof(VkPipelineSampleLocationsStateCreateInfoEXT)}, /* VkPipelineSampleLocationsStateCreateInfoEXT */
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_REQUIRED_SUBGROUP_SIZE_CREATE_INFO, 429, 1, sizeof(VkPipelineShaderStageRequiredSubgroupSizeCreateInfo)}, /* VkPipelineShaderStageRequiredSubgroupSizeCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_TESSELLATION_DOMAIN_ORIGIN_STATE_CREATE_INFO, 430, 1, sizeof(VkPipelineTessellationDomainOriginStateCreateInfo)}, /* VkPipelineTessellationDomainOriginStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO, 431, 2, sizeof(VkPipelineVertexInputDivisorStateCreateInfo)}, /* VkPipelineVertexInputDivisorStateCreateInfo */
    {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_DEPTH_CLIP_CONTROL_CREATE_INFO_EXT, 433, 1, sizeof(VkPipelineViewportDepthClipControlCreateInfoEXT)}, /* VkPipelineViewportDepthClipControlCreateInfoEXT */
    {VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, 434, 5, sizeof(VkPresentInfoKHR)}, /* VkPresentInfoKHR */
    {VK_STRUCTURE_TYPE_PROTECTED_SUBMIT_INFO, 439, 1, sizeof(VkProtectedSubmitInfo)}, /* VkProtectedSubmitInfo */
    {VK_STRUCTURE_TYPE_RENDER_PASS_ATTACHMENT_BEGIN_INFO, 440, 2, sizeof(VkRenderPassAttachmentBeginInfo)}, /* VkRenderPassAttachmentBeginInfo */
    {VK_STRUCTURE_TYPE_RENDER_PASS_INPUT_ATTACHMENT_ASPECT_CREATE_INFO, 442, 2, sizeof(VkRenderPassInputAttachmentAspectCreateInfo)}, /* VkRenderPassInputAttachmentAspectCreateInfo */
    {VK_STRUCTURE_TYPE_RENDER_PASS_MULTIVIEW_CREATE_INFO, 444, 4, sizeof(VkRenderPassMultiviewCreateInfo)}, /* VkRenderPassMultiviewCreateInfo */
    {-1, 448, 1, sizeof(VkSubpassSampleLocationsEXT)}, /* VkSubpassSampleLocationsEXT */
    {VK_STRUCTURE_TYPE_RENDER_PASS_SAMPLE_LOCATIONS_BEGIN_INFO_EXT, 449, 3, sizeof(VkRenderPassSampleLocationsBeginInfoEXT)}, /* VkRenderPassSampleLocationsBeginInfoEXT */
    {VK_STRUCTURE_TYPE_SAMPLER_REDUCTION_MODE_CREATE_INFO, 452, 1, sizeof(VkSamplerReductionModeCreateInfo)}, /* VkSamplerReductionModeCreateInfo */
    {VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_IMAGE_FORMAT_PROPERTIES, 453, 1, sizeof(VkSamplerYcbcrConversionImageFormatProperties)}, /* VkSamplerYcbcrConversionImageFormatProperties */
    {VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO, 454, 2, sizeof(VkSamplerYcbcrConversionInfo)}, /* VkSamplerYcbcrConversionInfo */
    {VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO, 456, 1, sizeof(VkSemaphoreTypeCreateInfo)}, /* VkSemaphoreTypeCreateInfo */
    {VK_STRUCTURE_TYPE_SUBPASS_DESCRIPTION_DEPTH_STENCIL_RESOLVE, 457, 2, sizeof(VkSubpassDescriptionDepthStencilResolve)}, /* VkSubpassDescriptionDepthStencilResolve */
    {VK_STRUCTURE_TYPE_SURFACE_CAPABILITIES_2_KHR, 459, 1, sizeof(VkSurfaceCapabilities2KHR)}, /* VkSurfaceCapabilities2KHR */
    {VK_STRUCTURE_TYPE_SURFACE_FORMAT_2_KHR, 460, 1, sizeof(VkSurfaceFormat2KHR)}, /* VkSurfaceFormat2KHR */
    {VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, 461, 4, sizeof(VkSwapchainCreateInfoKHR)}, /* VkSwapchainCreateInfoKHR */
    {VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO, 465, 3, sizeof(VkTimelineSemaphoreSubmitInfo)}, /* VkTimelineSemaphoreSubmitInfo */
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET_INLINE_UNIFORM_BLOCK, 468, 2, sizeof(VkWriteDescriptorSetInlineUniformBlock)}, /* VkWriteDescriptorSetInlineUniformBlock */
    {-1, 470, 3, sizeof(args_vkCreateInstance)}, /* args_vkCreateInstance */
    {-1, 473, 2, sizeof(args_vkDestroyInstance)}, /* args_vkDestroyInstance */
    {-1, 475, 3, sizeof(args_vkEnumeratePhysicalDevices)}, /* args_vkEnumeratePhysicalDevices */
    {-1, 478, 2, sizeof(args_vkGetPhysicalDeviceFeatures)}, /* args_vkGetPhysicalDeviceFeatures */
    {-1, 480, 2, sizeof(args_vkGetPhysicalDeviceFormatProperties)}, /* args_vkGetPhysicalDeviceFormatProperties */
    {-1, 482, 2, sizeof(args_vkGetPhysicalDeviceImageFormatProperties)}, /* args_vkGetPhysicalDeviceImageFormatProperties */
    {-1, 484, 2, sizeof(args_vkGetPhysicalDeviceProperties)}, /* args_vkGetPhysicalDeviceProperties */
    {-1, 486, 3, sizeof(args_vkGetPhysicalDeviceQueueFamilyProperties)}, /* args_vkGetPhysicalDeviceQueueFamilyProperties */
    {-1, 489, 2, sizeof(args_vkGetPhysicalDeviceMemoryProperties)}, /* args_vkGetPhysicalDeviceMemoryProperties */
    {-1, 491, 2, sizeof(args_vkGetInstanceProcAddr)}, /* args_vkGetInstanceProcAddr */
    {-1, 493, 2, sizeof(args_vkGetDeviceProcAddr)}, /* args_vkGetDeviceProcAddr */
    {-1, 495, 4, sizeof(args_vkCreateDevice)}, /* args_vkCreateDevice */
    {-1, 499, 2, sizeof(args_vkDestroyDevice)}, /* args_vkDestroyDevice */
    {-1, 501, 3, sizeof(args_vkEnumerateInstanceExtensionProperties)}, /* args_vkEnumerateInstanceExtensionProperties */
    {-1, 504, 4, sizeof(args_vkEnumerateDeviceExtensionProperties)}, /* args_vkEnumerateDeviceExtensionProperties */
    {-1, 508, 2, sizeof(args_vkEnumerateInstanceLayerProperties)}, /* args_vkEnumerateInstanceLayerProperties */
    {-1, 510, 3, sizeof(args_vkEnumerateDeviceLayerProperties)}, /* args_vkEnumerateDeviceLayerProperties */
    {-1, 513, 2, sizeof(args_vkGetDeviceQueue)}, /* args_vkGetDeviceQueue */
    {-1, 515, 3, sizeof(args_vkQueueSubmit)}, /* args_vkQueueSubmit */
    {-1, 518, 1, sizeof(args_vkQueueWaitIdle)}, /* args_vkQueueWaitIdle */
    {-1, 519, 1, sizeof(args_vkDeviceWaitIdle)}, /* args_vkDeviceWaitIdle */
    {-1, 520, 4, sizeof(args_vkAllocateMemory)}, /* args_vkAllocateMemory */
    {-1, 524, 3, sizeof(args_vkFreeMemory)}, /* args_vkFreeMemory */
    {-1, 527, 3, sizeof(args_vkMapMemory)}, /* args_vkMapMemory */
    {-1, 530, 2, sizeof(args_vkUnmapMemory)}, /* args_vkUnmapMemory */
    {-1, 532, 2, sizeof(args_vkFlushMappedMemoryRanges)}, /* args_vkFlushMappedMemoryRanges */
    {-1, 534, 2, sizeof(args_vkInvalidateMappedMemoryRanges)}, /* args_vkInvalidateMappedMemoryRanges */
    {-1, 536, 3, sizeof(args_vkGetDeviceMemoryCommitment)}, /* args_vkGetDeviceMemoryCommitment */
    {-1, 539, 3, sizeof(args_vkBindBufferMemory)}, /* args_vkBindBufferMemory */
    {-1, 542, 3, sizeof(args_vkBindImageMemory)}, /* args_vkBindImageMemory */
    {-1, 545, 3, sizeof(args_vkGetBufferMemoryRequirements)}, /* args_vkGetBufferMemoryRequirements */
    {-1, 548, 3, sizeof(args_vkGetImageMemoryRequirements)}, /* args_vkGetImageMemoryRequirements */
    {-1, 551, 4, sizeof(args_vkGetImageSparseMemoryRequirements)}, /* args_vkGetImageSparseMemoryRequirements */
    {-1, 555, 3, sizeof(args_vkGetPhysicalDeviceSparseImageFormatProperties)}, /* args_vkGetPhysicalDeviceSparseImageFormatProperties */
    {-1, 558, 3, sizeof(args_vkQueueBindSparse)}, /* args_vkQueueBindSparse */
    {-1, 561, 4, sizeof(args_vkCreateFence)}, /* args_vkCreateFence */
    {-1, 565, 3, sizeof(args_vkDestroyFence)}, /* args_vkDestroyFence */
    {-1, 568, 2, sizeof(args_vkResetFences)}, /* args_vkResetFences */
    {-1, 570, 2, sizeof(args_vkGetFenceStatus)}, /* args_vkGetFenceStatus */
    {-1, 572, 2, sizeof(args_vkWaitForFences)}, /* args_vkWaitForFences */
    {-1, 574, 4, sizeof(args_vkCreateSemaphore)}, /* args_vkCreateSemaphore */
    {-1, 578, 3, sizeof(args_vkDestroySemaphore)}, /* args_vkDestroySemaphore */
    {-1, 581, 4, sizeof(args_vkCreateQueryPool)}, /* args_vkCreateQueryPool */
    {-1, 585, 3, sizeof(args_vkDestroyQueryPool)}, /* args_vkDestroyQueryPool */
    {-1, 588, 3, sizeof(args_vkGetQueryPoolResults)}, /* args_vkGetQueryPoolResults */
    {-1, 591, 4, sizeof(args_vkCreateBuffer)}, /* args_vkCreateBuffer */
    {-1, 595, 3, sizeof(args_vkDestroyBuffer)}, /* args_vkDestroyBuffer */
    {-1, 598, 4, sizeof(args_vkCreateImage)}, /* args_vkCreateImage */
    {-1, 602, 3, sizeof(args_vkDestroyImage)}, /* args_vkDestroyImage */
    {-1, 605, 4, sizeof(args_vkGetImageSubresourceLayout)}, /* args_vkGetImageSubresourceLayout */
    {-1, 609, 4, sizeof(args_vkCreateImageView)}, /* args_vkCreateImageView */
    {-1, 613, 3, sizeof(args_vkDestroyImageView)}, /* args_vkDestroyImageView */
    {-1, 616, 4, sizeof(args_vkCreateCommandPool)}, /* args_vkCreateCommandPool */
    {-1, 620, 3, sizeof(args_vkDestroyCommandPool)}, /* args_vkDestroyCommandPool */
    {-1, 623, 2, sizeof(args_vkResetCommandPool)}, /* args_vkResetCommandPool */
    {-1, 625, 3, sizeof(args_vkAllocateCommandBuffers)}, /* args_vkAllocateCommandBuffers */
    {-1, 628, 3, sizeof(args_vkFreeCommandBuffers)}, /* args_vkFreeCommandBuffers */
    {-1, 631, 2, sizeof(args_vkBeginCommandBuffer)}, /* args_vkBeginCommandBuffer */
    {-1, 633, 1, sizeof(args_vkEndCommandBuffer)}, /* args_vkEndCommandBuffer */
    {-1, 634, 1, sizeof(args_vkResetCommandBuffer)}, /* args_vkResetCommandBuffer */
    {-1, 635, 4, sizeof(args_vkCmdCopyBuffer)}, /* args_vkCmdCopyBuffer */
    {-1, 639, 4, sizeof(args_vkCmdCopyImage)}, /* args_vkCmdCopyImage */
    {-1, 643, 4, sizeof(args_vkCmdCopyBufferToImage)}, /* args_vkCmdCopyBufferToImage */
    {-1, 647, 4, sizeof(args_vkCmdCopyImageToBuffer)}, /* args_vkCmdCopyImageToBuffer */
    {-1, 651, 3, sizeof(args_vkCmdUpdateBuffer)}, /* args_vkCmdUpdateBuffer */
    {-1, 654, 2, sizeof(args_vkCmdFillBuffer)}, /* args_vkCmdFillBuffer */
    {-1, 656, 4, sizeof(args_vkCmdPipelineBarrier)}, /* args_vkCmdPipelineBarrier */
    {-1, 660, 2, sizeof(args_vkCmdBeginQuery)}, /* args_vkCmdBeginQuery */
    {-1, 662, 2, sizeof(args_vkCmdEndQuery)}, /* args_vkCmdEndQuery */
    {-1, 664, 2, sizeof(args_vkCmdResetQueryPool)}, /* args_vkCmdResetQueryPool */
    {-1, 666, 2, sizeof(args_vkCmdWriteTimestamp)}, /* args_vkCmdWriteTimestamp */
    {-1, 668, 3, sizeof(args_vkCmdCopyQueryPoolResults)}, /* args_vkCmdCopyQueryPoolResults */
    {-1, 671, 2, sizeof(args_vkCmdExecuteCommands)}, /* args_vkCmdExecuteCommands */
    {-1, 673, 4, sizeof(args_vkCreateEvent)}, /* args_vkCreateEvent */
    {-1, 677, 3, sizeof(args_vkDestroyEvent)}, /* args_vkDestroyEvent */
    {-1, 680, 2, sizeof(args_vkGetEventStatus)}, /* args_vkGetEventStatus */
    {-1, 682, 2, sizeof(args_vkSetEvent)}, /* args_vkSetEvent */
    {-1, 684, 2, sizeof(args_vkResetEvent)}, /* args_vkResetEvent */
    {-1, 686, 4, sizeof(args_vkCreateBufferView)}, /* args_vkCreateBufferView */
    {-1, 690, 3, sizeof(args_vkDestroyBufferView)}, /* args_vkDestroyBufferView */
    {-1, 693, 4, sizeof(args_vkCreateShaderModule)}, /* args_vkCreateShaderModule */
    {-1, 697, 3, sizeof(args_vkDestroyShaderModule)}, /* args_vkDestroyShaderModule */
    {-1, 700, 4, sizeof(args_vkCreatePipelineCache)}, /* args_vkCreatePipelineCache */
    {-1, 704, 3, sizeof(args_vkDestroyPipelineCache)}, /* args_vkDestroyPipelineCache */
    {-1, 707, 4, sizeof(args_vkGetPipelineCacheData)}, /* args_vkGetPipelineCacheData */
    {-1, 711, 3, sizeof(args_vkMergePipelineCaches)}, /* args_vkMergePipelineCaches */
    {-1, 714, 5, sizeof(args_vkCreateComputePipelines)}, /* args_vkCreateComputePipelines */
    {-1, 719, 3, sizeof(args_vkDestroyPipeline)}, /* args_vkDestroyPipeline */
    {-1, 722, 4, sizeof(args_vkCreatePipelineLayout)}, /* args_vkCreatePipelineLayout */
    {-1, 726, 3, sizeof(args_vkDestroyPipelineLayout)}, /* args_vkDestroyPipelineLayout */
    {-1, 729, 4, sizeof(args_vkCreateSampler)}, /* args_vkCreateSampler */
    {-1, 733, 3, sizeof(args_vkDestroySampler)}, /* args_vkDestroySampler */
    {-1, 736, 4, sizeof(args_vkCreateDescriptorSetLayout)}, /* args_vkCreateDescriptorSetLayout */
    {-1, 740, 3, sizeof(args_vkDestroyDescriptorSetLayout)}, /* args_vkDestroyDescriptorSetLayout */
    {-1, 743, 4, sizeof(args_vkCreateDescriptorPool)}, /* args_vkCreateDescriptorPool */
    {-1, 747, 3, sizeof(args_vkDestroyDescriptorPool)}, /* args_vkDestroyDescriptorPool */
    {-1, 750, 2, sizeof(args_vkResetDescriptorPool)}, /* args_vkResetDescriptorPool */
    {-1, 752, 3, sizeof(args_vkAllocateDescriptorSets)}, /* args_vkAllocateDescriptorSets */
    {-1, 755, 3, sizeof(args_vkFreeDescriptorSets)}, /* args_vkFreeDescriptorSets */
    {-1, 758, 3, sizeof(args_vkUpdateDescriptorSets)}, /* args_vkUpdateDescriptorSets */
    {-1, 761, 2, sizeof(args_vkCmdBindPipeline)}, /* args_vkCmdBindPipeline */
    {-1, 763, 4, sizeof(args_vkCmdBindDescriptorSets)}, /* args_vkCmdBindDescriptorSets */
    {-1, 767, 4, sizeof(args_vkCmdClearColorImage)}, /* args_vkCmdClearColorImage */
    {-1, 771, 1, sizeof(args_vkCmdDispatch)}, /* args_vkCmdDispatch */
    {-1, 772, 2, sizeof(args_vkCmdDispatchIndirect)}, /* args_vkCmdDispatchIndirect */
    {-1, 774, 2, sizeof(args_vkCmdSetEvent)}, /* args_vkCmdSetEvent */
    {-1, 776, 2, sizeof(args_vkCmdResetEvent)}, /* args_vkCmdResetEvent */
    {-1, 778, 5, sizeof(args_vkCmdWaitEvents)}, /* args_vkCmdWaitEvents */
    {-1, 783, 3, sizeof(args_vkCmdPushConstants)}, /* args_vkCmdPushConstants */
    {-1, 786, 5, sizeof(args_vkCreateGraphicsPipelines)}, /* args_vkCreateGraphicsPipelines */
    {-1, 791, 4, sizeof(args_vkCreateFramebuffer)}, /* args_vkCreateFramebuffer */
    {-1, 795, 3, sizeof(args_vkDestroyFramebuffer)}, /* args_vkDestroyFramebuffer */
    {-1, 798, 4, sizeof(args_vkCreateRenderPass)}, /* args_vkCreateRenderPass */
    {-1, 802, 3, sizeof(args_vkDestroyRenderPass)}, /* args_vkDestroyRenderPass */
    {-1, 805, 3, sizeof(args_vkGetRenderAreaGranularity)}, /* args_vkGetRenderAreaGranularity */
    {-1, 808, 2, sizeof(args_vkCmdSetViewport)}, /* args_vkCmdSetViewport */
    {-1, 810, 2, sizeof(args_vkCmdSetScissor)}, /* args_vkCmdSetScissor */
    {-1, 812, 1, sizeof(args_vkCmdSetLineWidth)}, /* args_vkCmdSetLineWidth */
    {-1, 813, 1, sizeof(args_vkCmdSetDepthBias)}, /* args_vkCmdSetDepthBias */
    {-1, 814, 2, sizeof(args_vkCmdSetBlendConstants)}, /* args_vkCmdSetBlendConstants */
    {-1, 816, 1, sizeof(args_vkCmdSetDepthBounds)}, /* args_vkCmdSetDepthBounds */
    {-1, 817, 1, sizeof(args_vkCmdSetStencilCompareMask)}, /* args_vkCmdSetStencilCompareMask */
    {-1, 818, 1, sizeof(args_vkCmdSetStencilWriteMask)}, /* args_vkCmdSetStencilWriteMask */
    {-1, 819, 1, sizeof(args_vkCmdSetStencilReference)}, /* args_vkCmdSetStencilReference */
    {-1, 820, 2, sizeof(args_vkCmdBindIndexBuffer)}, /* args_vkCmdBindIndexBuffer */
    {-1, 822, 3, sizeof(args_vkCmdBindVertexBuffers)}, /* args_vkCmdBindVertexBuffers */
    {-1, 825, 1, sizeof(args_vkCmdDraw)}, /* args_vkCmdDraw */
    {-1, 826, 1, sizeof(args_vkCmdDrawIndexed)}, /* args_vkCmdDrawIndexed */
    {-1, 827, 2, sizeof(args_vkCmdDrawIndirect)}, /* args_vkCmdDrawIndirect */
    {-1, 829, 2, sizeof(args_vkCmdDrawIndexedIndirect)}, /* args_vkCmdDrawIndexedIndirect */
    {-1, 831, 4, sizeof(args_vkCmdBlitImage)}, /* args_vkCmdBlitImage */
    {-1, 835, 4, sizeof(args_vkCmdClearDepthStencilImage)}, /* args_vkCmdClearDepthStencilImage */
    {-1, 839, 3, sizeof(args_vkCmdClearAttachments)}, /* args_vkCmdClearAttachments */
    {-1, 842, 4, sizeof(args_vkCmdResolveImage)}, /* args_vkCmdResolveImage */
    {-1, 846, 2, sizeof(args_vkCmdBeginRenderPass)}, /* args_vkCmdBeginRenderPass */
    {-1, 848, 1, sizeof(args_vkCmdNextSubpass)}, /* args_vkCmdNextSubpass */
    {-1, 849, 1, sizeof(args_vkCmdEndRenderPass)}, /* args_vkCmdEndRenderPass */
    {-1, 850, 1, sizeof(args_vkEnumerateInstanceVersion)}, /* args_vkEnumerateInstanceVersion */
    {-1, 851, 2, sizeof(args_vkBindBufferMemory2)}, /* args_vkBindBufferMemory2 */
    {-1, 853, 2, sizeof(args_vkBindImageMemory2)}, /* args_vkBindImageMemory2 */
    {-1, 855, 2, sizeof(args_vkGetDeviceGroupPeerMemoryFeatures)}, /* args_vkGetDeviceGroupPeerMemoryFeatures */
    {-1, 857, 1, sizeof(args_vkCmdSetDeviceMask)}, /* args_vkCmdSetDeviceMask */
    {-1, 858, 3, sizeof(args_vkEnumeratePhysicalDeviceGroups)}, /* args_vkEnumeratePhysicalDeviceGroups */
    {-1, 861, 3, sizeof(args_vkGetImageMemoryRequirements2)}, /* args_vkGetImageMemoryRequirements2 */
    {-1, 864, 3, sizeof(args_vkGetBufferMemoryRequirements2)}, /* args_vkGetBufferMemoryRequirements2 */
    {-1, 867, 4, sizeof(args_vkGetImageSparseMemoryRequirements2)}, /* args_vkGetImageSparseMemoryRequirements2 */
    {-1, 871, 2, sizeof(args_vkGetPhysicalDeviceFeatures2)}, /* args_vkGetPhysicalDeviceFeatures2 */
    {-1, 873, 2, sizeof(args_vkGetPhysicalDeviceProperties2)}, /* args_vkGetPhysicalDeviceProperties2 */
    {-1, 875, 2, sizeof(args_vkGetPhysicalDeviceFormatProperties2)}, /* args_vkGetPhysicalDeviceFormatProperties2 */
    {-1, 877, 3, sizeof(args_vkGetPhysicalDeviceImageFormatProperties2)}, /* args_vkGetPhysicalDeviceImageFormatProperties2 */
    {-1, 880, 3, sizeof(args_vkGetPhysicalDeviceQueueFamilyProperties2)}, /* args_vkGetPhysicalDeviceQueueFamilyProperties2 */
    {-1, 883, 2, sizeof(args_vkGetPhysicalDeviceMemoryProperties2)}, /* args_vkGetPhysicalDeviceMemoryProperties2 */
    {-1, 885, 4, sizeof(args_vkGetPhysicalDeviceSparseImageFormatProperties2)}, /* args_vkGetPhysicalDeviceSparseImageFormatProperties2 */
    {-1, 889, 2, sizeof(args_vkTrimCommandPool)}, /* args_vkTrimCommandPool */
    {-1, 891, 3, sizeof(args_vkGetDeviceQueue2)}, /* args_vkGetDeviceQueue2 */
    {-1, 894, 3, sizeof(args_vkGetPhysicalDeviceExternalBufferProperties)}, /* args_vkGetPhysicalDeviceExternalBufferProperties */
    {-1, 897, 3, sizeof(args_vkGetPhysicalDeviceExternalFenceProperties)}, /* args_vkGetPhysicalDeviceExternalFenceProperties */
    {-1, 900, 3, sizeof(args_vkGetPhysicalDeviceExternalSemaphoreProperties)}, /* args_vkGetPhysicalDeviceExternalSemaphoreProperties */
    {-1, 903, 1, sizeof(args_vkCmdDispatchBase)}, /* args_vkCmdDispatchBase */
    {-1, 904, 4, sizeof(args_vkCreateDescriptorUpdateTemplate)}, /* args_vkCreateDescriptorUpdateTemplate */
    {-1, 908, 3, sizeof(args_vkDestroyDescriptorUpdateTemplate)}, /* args_vkDestroyDescriptorUpdateTemplate */
    {-1, 911, 4, sizeof(args_vkUpdateDescriptorSetWithTemplate)}, /* args_vkUpdateDescriptorSetWithTemplate */
    {-1, 915, 3, sizeof(args_vkGetDescriptorSetLayoutSupport)}, /* args_vkGetDescriptorSetLayoutSupport */
    {-1, 918, 4, sizeof(args_vkCreateSamplerYcbcrConversion)}, /* args_vkCreateSamplerYcbcrConversion */
    {-1, 922, 3, sizeof(args_vkDestroySamplerYcbcrConversion)}, /* args_vkDestroySamplerYcbcrConversion */
    {-1, 925, 2, sizeof(args_vkResetQueryPool)}, /* args_vkResetQueryPool */
    {-1, 927, 3, sizeof(args_vkGetSemaphoreCounterValue)}, /* args_vkGetSemaphoreCounterValue */
    {-1, 930, 2, sizeof(args_vkWaitSemaphores)}, /* args_vkWaitSemaphores */
    {-1, 932, 2, sizeof(args_vkSignalSemaphore)}, /* args_vkSignalSemaphore */
    {-1, 934, 2, sizeof(args_vkGetBufferDeviceAddress)}, /* args_vkGetBufferDeviceAddress */
    {-1, 936, 2, sizeof(args_vkGetBufferOpaqueCaptureAddress)}, /* args_vkGetBufferOpaqueCaptureAddress */
    {-1, 938, 2, sizeof(args_vkGetDeviceMemoryOpaqueCaptureAddress)}, /* args_vkGetDeviceMemoryOpaqueCaptureAddress */
    {-1, 940, 3, sizeof(args_vkCmdDrawIndirectCount)}, /* args_vkCmdDrawIndirectCount */
    {-1, 943, 3, sizeof(args_vkCmdDrawIndexedIndirectCount)}, /* args_vkCmdDrawIndexedIndirectCount */
    {-1, 946, 4, sizeof(args_vkCreateRenderPass2)}, /* args_vkCreateRenderPass2 */
    {-1, 950, 3, sizeof(args_vkCmdBeginRenderPass2)}, /* args_vkCmdBeginRenderPass2 */
    {-1, 953, 3, sizeof(args_vkCmdNextSubpass2)}, /* args_vkCmdNextSubpass2 */
    {-1, 956, 2, sizeof(args_vkCmdEndRenderPass2)}, /* args_vkCmdEndRenderPass2 */
    {-1, 958, 3, sizeof(args_vkGetPhysicalDeviceToolProperties)}, /* args_vkGetPhysicalDeviceToolProperties */
    {-1, 961, 4, sizeof(args_vkCreatePrivateDataSlot)}, /* args_vkCreatePrivateDataSlot */
    {-1, 965, 3, sizeof(args_vkDestroyPrivateDataSlot)}, /* args_vkDestroyPrivateDataSlot */
    {-1, 968, 2, sizeof(args_vkSetPrivateData)}, /* args_vkSetPrivateData */
    {-1, 970, 3, sizeof(args_vkGetPrivateData)}, /* args_vkGetPrivateData */
    {-1, 973, 2, sizeof(args_vkCmdPipelineBarrier2)}, /* args_vkCmdPipelineBarrier2 */
    {-1, 975, 2, sizeof(args_vkCmdWriteTimestamp2)}, /* args_vkCmdWriteTimestamp2 */
    {-1, 977, 3, sizeof(args_vkQueueSubmit2)}, /* args_vkQueueSubmit2 */
    {-1, 980, 2, sizeof(args_vkCmdCopyBuffer2)}, /* args_vkCmdCopyBuffer2 */
    {-1, 982, 2, sizeof(args_vkCmdCopyImage2)}, /* args_vkCmdCopyImage2 */
    {-1, 984, 2, sizeof(args_vkCmdCopyBufferToImage2)}, /* args_vkCmdCopyBufferToImage2 */
    {-1, 986, 2, sizeof(args_vkCmdCopyImageToBuffer2)}, /* args_vkCmdCopyImageToBuffer2 */
    {-1, 988, 3, sizeof(args_vkGetDeviceBufferMemoryRequirements)}, /* args_vkGetDeviceBufferMemoryRequirements */
    {-1, 991, 3, sizeof(args_vkGetDeviceImageMemoryRequirements)}, /* args_vkGetDeviceImageMemoryRequirements */
    {-1, 994, 4, sizeof(args_vkGetDeviceImageSparseMemoryRequirements)}, /* args_vkGetDeviceImageSparseMemoryRequirements */
    {-1, 998, 3, sizeof(args_vkCmdSetEvent2)}, /* args_vkCmdSetEvent2 */
    {-1, 1001, 2, sizeof(args_vkCmdResetEvent2)}, /* args_vkCmdResetEvent2 */
    {-1, 1003, 3, sizeof(args_vkCmdWaitEvents2)}, /* args_vkCmdWaitEvents2 */
    {-1, 1006, 2, sizeof(args_vkCmdBlitImage2)}, /* args_vkCmdBlitImage2 */
    {-1, 1008, 2, sizeof(args_vkCmdResolveImage2)}, /* args_vkCmdResolveImage2 */
    {-1, 1010, 2, sizeof(args_vkCmdBeginRendering)}, /* args_vkCmdBeginRendering */
    {-1, 1012, 1, sizeof(args_vkCmdEndRendering)}, /* args_vkCmdEndRendering */
    {-1, 1013, 1, sizeof(args_vkCmdSetCullMode)}, /* args_vkCmdSetCullMode */
    {-1, 1014, 1, sizeof(args_vkCmdSetFrontFace)}, /* args_vkCmdSetFrontFace */
    {-1, 1015, 1, sizeof(args_vkCmdSetPrimitiveTopology)}, /* args_vkCmdSetPrimitiveTopology */
    {-1, 1016, 2, sizeof(args_vkCmdSetViewportWithCount)}, /* args_vkCmdSetViewportWithCount */
    {-1, 1018, 2, sizeof(args_vkCmdSetScissorWithCount)}, /* args_vkCmdSetScissorWithCount */
    {-1, 1020, 5, sizeof(args_vkCmdBindVertexBuffers2)}, /* args_vkCmdBindVertexBuffers2 */
    {-1, 1025, 1, sizeof(args_vkCmdSetDepthTestEnable)}, /* args_vkCmdSetDepthTestEnable */
    {-1, 1026, 1, sizeof(args_vkCmdSetDepthWriteEnable)}, /* args_vkCmdSetDepthWriteEnable */
    {-1, 1027, 1, sizeof(args_vkCmdSetDepthCompareOp)}, /* args_vkCmdSetDepthCompareOp */
    {-1, 1028, 1, sizeof(args_vkCmdSetDepthBoundsTestEnable)}, /* args_vkCmdSetDepthBoundsTestEnable */
    {-1, 1029, 1, sizeof(args_vkCmdSetStencilTestEnable)}, /* args_vkCmdSetStencilTestEnable */
    {-1, 1030, 1, sizeof(args_vkCmdSetStencilOp)}, /* args_vkCmdSetStencilOp */
    {-1, 1031, 1, sizeof(args_vkCmdSetRasterizerDiscardEnable)}, /* args_vkCmdSetRasterizerDiscardEnable */
    {-1, 1032, 1, sizeof(args_vkCmdSetDepthBiasEnable)}, /* args_vkCmdSetDepthBiasEnable */
    {-1, 1033, 1, sizeof(args_vkCmdSetPrimitiveRestartEnable)}, /* args_vkCmdSetPrimitiveRestartEnable */
    {-1, 1034, 1, sizeof(args_vkCmdSetDepthClampEnableEXT)}, /* args_vkCmdSetDepthClampEnableEXT */
    {-1, 1035, 1, sizeof(args_vkCmdSetPolygonModeEXT)}, /* args_vkCmdSetPolygonModeEXT */
    {-1, 1036, 1, sizeof(args_vkCmdSetRasterizationSamplesEXT)}, /* args_vkCmdSetRasterizationSamplesEXT */
    {-1, 1037, 2, sizeof(args_vkCmdSetSampleMaskEXT)}, /* args_vkCmdSetSampleMaskEXT */
    {-1, 1039, 1, sizeof(args_vkCmdSetAlphaToCoverageEnableEXT)}, /* args_vkCmdSetAlphaToCoverageEnableEXT */
    {-1, 1040, 1, sizeof(args_vkCmdSetAlphaToOneEnableEXT)}, /* args_vkCmdSetAlphaToOneEnableEXT */
    {-1, 1041, 1, sizeof(args_vkCmdSetLogicOpEnableEXT)}, /* args_vkCmdSetLogicOpEnableEXT */
    {-1, 1042, 2, sizeof(args_vkCmdSetColorBlendEnableEXT)}, /* args_vkCmdSetColorBlendEnableEXT */
    {-1, 1044, 2, sizeof(args_vkCmdSetColorBlendEquationEXT)}, /* args_vkCmdSetColorBlendEquationEXT */
    {-1, 1046, 2, sizeof(args_vkCmdSetColorWriteMaskEXT)}, /* args_vkCmdSetColorWriteMaskEXT */
    {-1, 1048, 1, sizeof(args_vkCmdSetTessellationDomainOriginEXT)}, /* args_vkCmdSetTessellationDomainOriginEXT */
    {-1, 1049, 1, sizeof(args_vkCmdSetSampleLocationsEnableEXT)}, /* args_vkCmdSetSampleLocationsEnableEXT */
    {-1, 1050, 1, sizeof(args_vkCmdSetLineRasterizationModeEXT)}, /* args_vkCmdSetLineRasterizationModeEXT */
    {-1, 1051, 1, sizeof(args_vkCmdSetLineStippleEnableEXT)}, /* args_vkCmdSetLineStippleEnableEXT */
    {-1, 1052, 1, sizeof(args_vkCmdSetDepthClipNegativeOneToOneEXT)}, /* args_vkCmdSetDepthClipNegativeOneToOneEXT */
    {-1, 1053, 2, sizeof(args_vkCmdSetSampleLocationsEXT)}, /* args_vkCmdSetSampleLocationsEXT */
    {-1, 1055, 2, sizeof(args_vkGetPhysicalDeviceMultisamplePropertiesEXT)}, /* args_vkGetPhysicalDeviceMultisamplePropertiesEXT */
    {-1, 1057, 3, sizeof(args_vkGetMemoryHostPointerPropertiesEXT)}, /* args_vkGetMemoryHostPointerPropertiesEXT */
};
static const uint8_t handle_points[] = {1, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0};
#endif
