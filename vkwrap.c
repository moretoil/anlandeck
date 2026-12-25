// Wrapper libvulkan.so.1 for /opt/angle:
// Intercepts ANGLE's dlopen("libvulkan.so.1") + dlsym("vkGetInstanceProcAddr"),
// logs vkCreateInstance extensions/result, and strips VK_KHR_display so Turnip KGSL
// does not return VK_ERROR_INITIALIZATION_FAILED ("I can't KHR_display").
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <vulkan/vulkan.h>

static void *real_vk_handle(void) {
    static void *handle = NULL;
    if (!handle) {
        handle = dlopen("/usr/lib/libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
        if (!handle) {
            fprintf(stderr, "[vkwrap] dlopen /usr/lib/libvulkan.so.1 failed: %s\n", dlerror());
        }
    }
    return handle;
}

static PFN_vkGetInstanceProcAddr real_gipa_fn(void) {
    static PFN_vkGetInstanceProcAddr fn = NULL;
    if (!fn) {
        void *h = real_vk_handle();
        if (h) {
            fn = (PFN_vkGetInstanceProcAddr)dlsym(h, "vkGetInstanceProcAddr");
        }
    }
    return fn;
}

static PFN_vkCreateInstance real_create_instance_fn(void) {
    static PFN_vkCreateInstance fn = NULL;
    if (!fn) {
        PFN_vkGetInstanceProcAddr gipa = real_gipa_fn();
        if (gipa) {
            fn = (PFN_vkCreateInstance)gipa(VK_NULL_HANDLE, "vkCreateInstance");
        }
    }
    return fn;
}

static VKAPI_ATTR VkResult VKAPI_CALL wrapped_vkCreateInstance(
    const VkInstanceCreateInfo *pCreateInfo,
    const VkAllocationCallbacks *pAllocator,
    VkInstance *pInstance)
{
    PFN_vkCreateInstance fn = real_create_instance_fn();
    if (!fn) {
        fprintf(stderr, "[vkwrap] missing real vkCreateInstance\n");
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    if (!pCreateInfo || pCreateInfo->enabledExtensionCount == 0) {
        fprintf(stderr, "[vkwrap] vkCreateInstance exts=0\n");
        VkResult r = fn(pCreateInfo, pAllocator, pInstance);
        fprintf(stderr, "[vkwrap] vkCreateInstance rc=%d\n", r);
        return r;
    }
    const char **filtered = (const char **)malloc(sizeof(char *) * pCreateInfo->enabledExtensionCount);
    uint32_t out = 0;
    for (uint32_t i = 0; i < pCreateInfo->enabledExtensionCount; i++) {
        const char *name = pCreateInfo->ppEnabledExtensionNames[i];
        fprintf(stderr, "[vkwrap] ext[%u]=%s\n", i, name ? name : "NULL");
        if (name && strcmp(name, "VK_KHR_display") == 0) {
            fprintf(stderr, "[vkwrap] STRIPPED VK_KHR_display\n");
            continue;
        }
        filtered[out++] = name;
    }
    VkInstanceCreateInfo copy = *pCreateInfo;
    copy.enabledExtensionCount = out;
    copy.ppEnabledExtensionNames = filtered;
    VkResult res = fn(&copy, pAllocator, pInstance);
    fprintf(stderr, "[vkwrap] vkCreateInstance rc=%d\n", res);
    free(filtered);
    return res;
}

VKAPI_ATTR VkResult VKAPI_CALL vkCreateInstance(
    const VkInstanceCreateInfo *pCreateInfo,
    const VkAllocationCallbacks *pAllocator,
    VkInstance *pInstance)
{
    return wrapped_vkCreateInstance(pCreateInfo, pAllocator, pInstance);
}

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL vkGetInstanceProcAddr(
    VkInstance instance,
    const char *pName)
{
    PFN_vkGetInstanceProcAddr gipa = real_gipa_fn();
    if (!gipa) {
        return NULL;
    }
    if (pName && strcmp(pName, "vkCreateInstance") == 0) {
        fprintf(stderr, "[vkwrap] gipa(vkCreateInstance)\n");
        return (PFN_vkVoidFunction)wrapped_vkCreateInstance;
    }
    return gipa(instance, pName);
}

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL vkGetDeviceProcAddr(
    VkDevice device,
    const char *pName)
{
    static PFN_vkGetDeviceProcAddr fn = NULL;
    if (!fn) {
        void *h = real_vk_handle();
        if (h) fn = (PFN_vkGetDeviceProcAddr)dlsym(h, "vkGetDeviceProcAddr");
    }
    return fn ? fn(device, pName) : NULL;
}

VKAPI_ATTR VkResult VKAPI_CALL vkEnumerateInstanceExtensionProperties(
    const char *pLayerName,
    uint32_t *pPropertyCount,
    VkExtensionProperties *pProperties)
{
    static PFN_vkEnumerateInstanceExtensionProperties fn = NULL;
    if (!fn) {
        PFN_vkGetInstanceProcAddr gipa = real_gipa_fn();
        if (gipa) fn = (PFN_vkEnumerateInstanceExtensionProperties)gipa(VK_NULL_HANDLE, "vkEnumerateInstanceExtensionProperties");
    }
    return fn ? fn(pLayerName, pPropertyCount, pProperties) : VK_ERROR_INITIALIZATION_FAILED;
}

VKAPI_ATTR VkResult VKAPI_CALL vkEnumerateInstanceLayerProperties(
    uint32_t *pPropertyCount,
    VkLayerProperties *pProperties)
{
    static PFN_vkEnumerateInstanceLayerProperties fn = NULL;
    if (!fn) {
        PFN_vkGetInstanceProcAddr gipa = real_gipa_fn();
        if (gipa) fn = (PFN_vkEnumerateInstanceLayerProperties)gipa(VK_NULL_HANDLE, "vkEnumerateInstanceLayerProperties");
    }
    return fn ? fn(pPropertyCount, pProperties) : VK_ERROR_INITIALIZATION_FAILED;
}

VKAPI_ATTR VkResult VKAPI_CALL vkEnumerateInstanceVersion(uint32_t *pApiVersion) {
    static PFN_vkEnumerateInstanceVersion fn = NULL;
    if (!fn) {
        PFN_vkGetInstanceProcAddr gipa = real_gipa_fn();
        if (gipa) fn = (PFN_vkEnumerateInstanceVersion)gipa(VK_NULL_HANDLE, "vkEnumerateInstanceVersion");
    }
    return fn ? fn(pApiVersion) : VK_ERROR_INITIALIZATION_FAILED;
}
