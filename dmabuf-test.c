// Dual-buffer Turnip Vulkan dmabuf Wayland client (zero-copy via zwp_linux_dmabuf_v1).
#define _GNU_SOURCE
#include <dlfcn.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>
#include <vulkan/vulkan.h>

// Minimal Wayland wire protocol helpers
enum { DISP=1, REG=2, SYNC=3, COMP=4, DMABUF=5, WM=6, SURF=7, XDG=8, TOP=9, PARAMS0=10, BUF0=11, PARAMS1=12, BUF1=13, FRAME_BASE=14 };
#define FOURCC_ABGR8888 0x34324241u // DRM_FORMAT_ABGR8888 (matches VK_FORMAT_R8G8B8A8_UNORM on LE)

static uint32_t comp_name=0, dmabuf_name=0, wm_name=0;
static uint32_t comp_ver=0, dmabuf_ver=0, wm_ver=0;
static int wl_fd = -1;
static uint32_t cur_frame_id = FRAME_BASE;

static int frame_pending = 0, configured = 0;
static void send_msg_fd(uint32_t obj, uint16_t op, const void *payload, size_t len, int fd) {
    uint8_t buf[256];
    uint32_t hdr[2] = { obj, ((uint32_t)(8 + len) << 16) | op };
    memcpy(buf, hdr, 8);
    if (len) memcpy(buf + 8, payload, len);
    struct iovec iov = { buf, 8 + len };
    struct msghdr msg = { .msg_iov = &iov, .msg_iovlen = 1 };
    char cmsg_buf[CMSG_SPACE(sizeof(int))];
    if (fd >= 0) {
        msg.msg_control = cmsg_buf;
        msg.msg_controllen = sizeof(cmsg_buf);
        struct cmsghdr *cmsg = CMSG_FIRSTHDR(&msg);
        cmsg->cmsg_level = SOL_SOCKET;
        cmsg->cmsg_type = SCM_RIGHTS;
        cmsg->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(cmsg), &fd, sizeof(int));
    }
    if (sendmsg(wl_fd, &msg, MSG_NOSIGNAL) < 0) {
        perror("sendmsg");
        exit(1);
    }
}
static void send_msg(uint32_t obj, uint16_t op, const void *payload, size_t len) {
    send_msg_fd(obj, op, payload, len, -1);
}

static uint32_t read_u32(const uint8_t *p) { uint32_t v; memcpy(&v, p, 4); return v; }

static void dispatch_events(int nonblock) {
    static uint8_t rx[8192];
    static size_t used = 0;
    ssize_t n = recv(wl_fd, rx + used, sizeof(rx) - used, nonblock ? MSG_DONTWAIT : 0);
    if (n <= 0) return;
    used += (size_t)n;
    size_t off = 0;
    while (used - off >= 8) {
        uint32_t obj = read_u32(rx + off);
        uint32_t word = read_u32(rx + off + 4);
        uint16_t op = word & 0xffff;
        uint16_t size = word >> 16;
        if (size < 8 || used - off < size) break;
        const uint8_t *p = rx + off + 8;
        if (obj == REG && op == 0 && size >= 20) {
            uint32_t name = read_u32(p);
            uint32_t slen = read_u32(p + 4);
            const char *iface = (const char *)(p + 8);
            uint32_t pad = (slen + 3) & ~3u;
            uint32_t ver = read_u32(p + 8 + pad);
            if (!strcmp(iface, "wl_compositor")) { comp_name = name; comp_ver = ver < 4 ? ver : 4; }
            else if (!strcmp(iface, "zwp_linux_dmabuf_v1")) { dmabuf_name = name; dmabuf_ver = ver < 3 ? ver : 3; }
            else if (!strcmp(iface, "xdg_wm_base")) { wm_name = name; wm_ver = ver < 2 ? ver : 2; }
        } else if (obj == WM && op == 0) {
            uint32_t serial = read_u32(p);
            send_msg(WM, 3, &serial, 4); // pong
        } else if (obj == XDG && op == 0) {
            uint32_t serial = read_u32(p);
            send_msg(XDG, 4, &serial, 4); // ack_configure
            configured = 1;
        } else if (obj == DISP && op == 0) {
            uint32_t err_obj = read_u32(p), code = read_u32(p + 4), slen = read_u32(p + 8);
            fprintf(stderr, "wl_display.error obj=%u code=%u msg=%.*s\n", err_obj, code, (int)slen, (const char *)(p + 12));
            exit(2);
        } else if (obj == cur_frame_id && op == 0) {
            frame_pending = 0;
        }
        off += size;
    }
    if (off) {
        memmove(rx, rx + off, used - off);
        used -= off;
    }
}

static void bind_global(uint32_t name, const char *iface, uint32_t ver, uint32_t new_id) {
    uint8_t buf[128];
    uint32_t slen = (uint32_t)strlen(iface) + 1;
    uint32_t pad = (slen + 3) & ~3u;
    size_t off = 0;
    memcpy(buf + off, &name, 4); off += 4;
    memcpy(buf + off, &slen, 4); off += 4;
    memset(buf + off, 0, pad);
    memcpy(buf + off, iface, slen); off += pad;
    memcpy(buf + off, &ver, 4); off += 4;
    memcpy(buf + off, &new_id, 4); off += 4;
    send_msg(REG, 0, buf, off);
}

// Vulkan HAL structs
struct hw_module_t;
struct hw_device_t { uint32_t tag, version; struct hw_module_t *module; uint64_t reserved[12]; int (*close)(struct hw_device_t *); };
struct hw_module_methods_t { int (*open)(const struct hw_module_t *, const char *, struct hw_device_t **); };
struct hw_module_t { uint32_t tag; uint16_t mav, hav; const char *id, *name, *author; struct hw_module_methods_t *methods; void *dso; uint64_t reserved[25]; };
struct hwvulkan_device_t {
    struct hw_device_t common;
    void *enum_ext;
    PFN_vkCreateInstance CreateInstance;
    PFN_vkGetInstanceProcAddr GetInstanceProcAddr;
};

static uint32_t find_mem(const VkPhysicalDeviceMemoryProperties *mp, uint32_t bits) {
    for (uint32_t i = 0; i < mp->memoryTypeCount; i++)
        if ((bits & (1u << i)) && (mp->memoryTypes[i].propertyFlags & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT))
            return i;
    return 0;
}

static uint64_t now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    const char *runtime = getenv("XDG_RUNTIME_DIR");
    const char *disp = getenv("WAYLAND_DISPLAY");
    if (!runtime) runtime = "/data/data/dev.mvp/files/run";
    if (!disp) disp = "wayland-0";
    const char *vk_path = argc > 1 ? argv[1] : "/data/local/tmp/vulkan.ad07xx.so";

    wl_fd = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un addr = { .sun_family = AF_UNIX };
    snprintf(addr.sun_path, sizeof(addr.sun_path), "%s/%s", runtime, disp);
    if (connect(wl_fd, (void *)&addr, sizeof(addr)) != 0) { perror("connect wayland"); return 1; }

    uint32_t reg_id = REG, sync_id = SYNC;
    send_msg(DISP, 1, &reg_id, 4);
    send_msg(DISP, 0, &sync_id, 4);
    for (int i = 0; i < 10 && (!comp_name || !dmabuf_name || !wm_name); i++) dispatch_events(0);
    if (!comp_name || !dmabuf_name || !wm_name) {
        fprintf(stderr, "Missing globals comp=%u dmabuf=%u wm=%u\n", comp_name, dmabuf_name, wm_name);
        return 1;
    }
    bind_global(comp_name, "wl_compositor", comp_ver, COMP);
    bind_global(dmabuf_name, "zwp_linux_dmabuf_v1", dmabuf_ver, DMABUF);
    bind_global(wm_name, "xdg_wm_base", wm_ver, WM);

    uint32_t surf_id = SURF, xdg_id = XDG, top_id = TOP;
    send_msg(COMP, 0, &surf_id, 4);
    uint32_t xdg_args[2] = { xdg_id, surf_id };
    send_msg(WM, 2, xdg_args, 8);
    send_msg(XDG, 1, &top_id, 4);
    send_msg(SURF, 6, NULL, 0); // initial commit
    for (int i = 0; i < 10 && !configured; i++) dispatch_events(0);

    // Initialize Turnip Vulkan
    void *lib = dlopen(vk_path, RTLD_NOW | RTLD_LOCAL);
    if (!lib) { fprintf(stderr, "dlopen %s failed: %s\n", vk_path, dlerror()); return 1; }
    struct hw_module_t *hmi = dlsym(lib, "HMI");
    struct hw_device_t *raw = NULL;
    if (!hmi || hmi->methods->open(hmi, "vk0", &raw) != 0) { fprintf(stderr, "HAL open failed\n"); return 1; }
    struct hwvulkan_device_t *hal = (struct hwvulkan_device_t *)raw;
    PFN_vkGetInstanceProcAddr gipa = hal->GetInstanceProcAddr;

    VkApplicationInfo app = { .sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3 };
    VkInstanceCreateInfo ici = { .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app };
    VkInstance inst = VK_NULL_HANDLE;
    if (hal->CreateInstance(&ici, NULL, &inst) != VK_SUCCESS) { fprintf(stderr, "vkCreateInstance failed\n"); return 1; }

#define IPROC(n) PFN_##n n = (PFN_##n)gipa(inst, #n)
    IPROC(vkEnumeratePhysicalDevices);
    IPROC(vkGetPhysicalDeviceProperties);
    IPROC(vkGetPhysicalDeviceMemoryProperties);
    IPROC(vkCreateDevice);
    IPROC(vkGetDeviceProcAddr);
    uint32_t n = 1;
    VkPhysicalDevice gpu = VK_NULL_HANDLE;
    vkEnumeratePhysicalDevices(inst, &n, &gpu);
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(gpu, &props);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(gpu, &mp);
    printf("dmabuf-test GPU: %s\n", props.deviceName);

    const char *exts[] = { VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME, VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME };
    float prio = 1.0f;
    VkDeviceQueueCreateInfo qci = { .sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = 0, .queueCount = 1, .pQueuePriorities = &prio };
    VkDeviceCreateInfo dci = { .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qci, .enabledExtensionCount = 2, .ppEnabledExtensionNames = exts };
    VkDevice dev = VK_NULL_HANDLE;
    if (vkCreateDevice(gpu, &dci, NULL, &dev) != VK_SUCCESS) { fprintf(stderr, "vkCreateDevice failed\n"); return 1; }

#define DPROC(n) PFN_##n n = (PFN_##n)vkGetDeviceProcAddr(dev, #n)
    DPROC(vkGetDeviceQueue); DPROC(vkCreateImage); DPROC(vkGetImageMemoryRequirements);
    DPROC(vkGetImageSubresourceLayout); DPROC(vkAllocateMemory); DPROC(vkBindImageMemory);
    DPROC(vkGetMemoryFdKHR); DPROC(vkCreateCommandPool); DPROC(vkAllocateCommandBuffers);
    DPROC(vkResetCommandBuffer); DPROC(vkBeginCommandBuffer); DPROC(vkEndCommandBuffer);
    DPROC(vkCmdPipelineBarrier); DPROC(vkCmdClearColorImage);
    DPROC(vkQueueSubmit); DPROC(vkQueueWaitIdle);

    const uint32_t W = 640, H = 360;
    VkImage imgs[2];
    VkDeviceMemory mems[2];
    uint32_t buf_ids[2] = { BUF0, BUF1 };

    for (int i = 0; i < 2; i++) {
        VkExternalMemoryImageCreateInfo eci = {
            .sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
            .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
        };
        VkImageCreateInfo img_ci = {
            .sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext = &eci,
            .imageType = VK_IMAGE_TYPE_2D, .format = VK_FORMAT_R8G8B8A8_UNORM,
            .extent = { W, H, 1 }, .mipLevels = 1, .arrayLayers = 1,
            .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_LINEAR,
            .usage = VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
            .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED,
        };
        if (vkCreateImage(dev, &img_ci, NULL, &imgs[i]) != VK_SUCCESS) { fprintf(stderr, "vkCreateImage failed\n"); return 1; }
        VkMemoryRequirements req;
        vkGetImageMemoryRequirements(dev, imgs[i], &req);
        VkExportMemoryAllocateInfo exp = {
            .sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO,
            .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
        };
        VkMemoryAllocateInfo ai = {
            .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &exp,
            .allocationSize = req.size, .memoryTypeIndex = find_mem(&mp, req.memoryTypeBits),
        };
        if (vkAllocateMemory(dev, &ai, NULL, &mems[i]) != VK_SUCCESS) { fprintf(stderr, "vkAllocateMemory failed\n"); return 1; }
        vkBindImageMemory(dev, imgs[i], mems[i], 0);
        VkImageSubresource sub = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 0 };
        VkSubresourceLayout lay;
        vkGetImageSubresourceLayout(dev, imgs[i], &sub, &lay);
        int dma_fd = -1;
        VkMemoryGetFdInfoKHR fi = { .sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR, .memory = mems[i], .handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT };
        if (vkGetMemoryFdKHR(dev, &fi, &dma_fd) != VK_SUCCESS || dma_fd < 0) { fprintf(stderr, "vkGetMemoryFdKHR failed\n"); return 1; }

        uint32_t params_id = i == 0 ? PARAMS0 : PARAMS1;
        send_msg(DMABUF, 1, &params_id, 4); // create_params
        // add(fd, plane_idx=0, offset, stride, mod_hi=0, mod_lo=0)
        uint32_t add_args[5] = { 0, (uint32_t)lay.offset, (uint32_t)lay.rowPitch, 0, 0 };
        send_msg_fd(params_id, 1, add_args, sizeof(add_args), dma_fd);
        close(dma_fd);
        // create_immed(buffer_id, w, h, format, flags=0)
        uint32_t ci_args[5] = { buf_ids[i], W, H, FOURCC_ABGR8888, 0 };
        send_msg(params_id, 3, ci_args, sizeof(ci_args));
        printf("created dmabuf[%d] %ux%u stride=%u\n", i, W, H, (uint32_t)lay.rowPitch);
    }

    VkQueue q = VK_NULL_HANDLE;
    vkGetDeviceQueue(dev, 0, 0, &q);
    VkCommandPool pool = VK_NULL_HANDLE;
    VkCommandPoolCreateInfo pci = { .sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, .queueFamilyIndex = 0 };
    vkCreateCommandPool(dev, &pci, NULL, &pool);
    VkCommandBuffer cmd = VK_NULL_HANDLE;
    VkCommandBufferAllocateInfo cbai = { .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = 1 };
    vkAllocateCommandBuffers(dev, &cbai, &cmd);

    int frames = 0, idx = 0;
    uint64_t t0 = now_ms(), last_fps = t0;
    while (1) {
        double phase = (double)(now_ms() - t0) / 1000.0;
        VkClearColorValue color = { .float32 = {
            (float)(0.5 + 0.5 * sin(phase * 1.3)),
            (float)(0.5 + 0.5 * sin(phase * 1.7 + 2.0)),
            (float)(0.5 + 0.5 * sin(phase * 2.1 + 4.0)),
            1.0f
        }};
        vkResetCommandBuffer(cmd, 0);
        VkCommandBufferBeginInfo bi = { .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT };
        vkBeginCommandBuffer(cmd, &bi);
        VkImageSubresourceRange range = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 };
        VkImageMemoryBarrier b = {
            .sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
            .oldLayout = VK_IMAGE_LAYOUT_UNDEFINED, .newLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            .dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT,
            .image = imgs[idx], .subresourceRange = range,
        };
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, NULL, 0, NULL, 1, &b);
        vkCmdClearColorImage(cmd, imgs[idx], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &color, 1, &range);
        vkEndCommandBuffer(cmd);
        VkSubmitInfo si = { .sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cmd };
        vkQueueSubmit(q, 1, &si, VK_NULL_HANDLE);
        vkQueueWaitIdle(q);

        uint32_t attach[3] = { buf_ids[idx], 0, 0 };
        send_msg(SURF, 1, attach, sizeof(attach));
        int32_t dmg[4] = { 0, 0, (int32_t)W, (int32_t)H };
        send_msg(SURF, 2, dmg, sizeof(dmg));
        uint32_t frame_id = cur_frame_id++;
        if (frame_id == FRAME_BASE) cur_frame_id = FRAME_BASE + 1;
        cur_frame_id = frame_id;
        send_msg(SURF, 3, &frame_id, 4);
        frame_pending = 1;
        send_msg(SURF, 6, NULL, 0); // commit

        while (frame_pending) {
            dispatch_events(0);
        }
        cur_frame_id++;
        frames++;
        idx ^= 1;
        uint64_t t = now_ms();
        if (t - last_fps >= 1000) {
            printf("dmabuf FPS=%.2f (frames=%d)\n", frames * 1000.0 / (t - last_fps), frames);
            frames = 0;
            last_fps = t;
        }
    }
    return 0;
}
