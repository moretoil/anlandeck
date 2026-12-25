//! Turnip KGSL Vulkan backend for zero-copy `zwp_linux_dmabuf_v1` import.
//!
//! Imports client dmabuf fds via `VK_EXT_external_memory_dma_buf` into Turnip
//! (`libvulkan_turnip.so`, Android `hwvulkan_module_t`), GPU-copies them into a
//! persistent `AHardwareBuffer` (`VK_ANDROID_external_memory_android_hardware_buffer`),
//! and hands the `AHardwareBuffer` to the GLES3 presenter (`EGL_NATIVE_BUFFER_ANDROID`)
//! for 120 Hz display on `ANativeWindow` with zero CPU pixel copy.
use smithay::backend::allocator::{dmabuf::Dmabuf, Buffer as _, Fourcc};
use std::{
    collections::HashMap,
    ffi::{c_char, c_int, c_void, CStr, CString},
    os::unix::io::AsRawFd,
    ptr,
};

type VkHandle = u64;
type VkPtr = *mut c_void;
type VkResult = i32;
const VK_SUCCESS: VkResult = 0;
const VK_NULL: VkHandle = 0;

const VK_STRUCTURE_TYPE_APPLICATION_INFO: i32 = 0;
const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: i32 = 1;
const VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: i32 = 2;
const VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: i32 = 3;
const VK_STRUCTURE_TYPE_SUBMIT_INFO: i32 = 4;
const VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: i32 = 5;
const VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: i32 = 14;
const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: i32 = 8;
const VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: i32 = 39;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: i32 = 40;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: i32 = 42;
const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: i32 = 45;
const VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO: i32 = 1000072001;
const VK_STRUCTURE_TYPE_IMPORT_MEMORY_FD_INFO_KHR: i32 = 1000074000;
const VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID: i32 = 1000129003;
const VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO: i32 = 1000127000;

const VK_IMAGE_TYPE_2D: i32 = 1;
const VK_FORMAT_R8G8B8A8_UNORM: i32 = 37;
const VK_FORMAT_B8G8R8A8_UNORM: i32 = 44;
const VK_SAMPLE_COUNT_1_BIT: i32 = 1;
const VK_IMAGE_TILING_OPTIMAL: i32 = 0;
const VK_IMAGE_TILING_LINEAR: i32 = 1;
const VK_IMAGE_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
const VK_IMAGE_LAYOUT_UNDEFINED: i32 = 0;
const VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL: i32 = 6;
const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const VK_IMAGE_LAYOUT_GENERAL: i32 = 1;
const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 0x1;
const VK_ACCESS_TRANSFER_READ_BIT: u32 = 0x800;
const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 0x1;
const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;
const VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT: u32 = 0x200;
const VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID: u32 = 0x400;
const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 0x1;
const VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 0x2;
const VK_FENCE_CREATE_SIGNALED_BIT: u32 = 0x1;
const POOL_SLOTS: usize = 3;

// AHardwareBuffer constants
const AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM: u32 = 1;
const AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE: u64 = 1 << 8;
const AHARDWAREBUFFER_USAGE_GPU_FRAMEBUFFER: u64 = 1 << 9;

#[repr(C)]
struct AHardwareBufferDesc {
    width: u32,
    height: u32,
    layers: u32,
    format: u32,
    usage: u64,
    stride: u32,
    rfu0: u32,
    rfu1: u64,
}

#[link(name = "android")]
extern "C" {
    fn AHardwareBuffer_allocate(desc: *const AHardwareBufferDesc, out: *mut VkPtr) -> c_int;
    fn AHardwareBuffer_release(buf: VkPtr);
}

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> VkPtr;
    fn dlsym(handle: VkPtr, symbol: *const c_char) -> VkPtr;
    fn dlerror() -> *const c_char;
    fn dup(fd: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
}

#[repr(C)]
struct HwDevice {
    tag: u32,
    version: u32,
    module: *mut HwModule,
    reserved: [u64; 12],
    close: Option<unsafe extern "C" fn(*mut HwDevice) -> c_int>,
}
#[repr(C)]
struct HwModuleMethods {
    open: Option<unsafe extern "C" fn(*const HwModule, *const c_char, *mut *mut HwDevice) -> c_int>,
}
#[repr(C)]
struct HwModule {
    tag: u32,
    module_api_version: u16,
    hal_api_version: u16,
    id: *const c_char,
    name: *const c_char,
    author: *const c_char,
    methods: *const HwModuleMethods,
    dso: VkPtr,
    reserved: [u64; 25],
}

type GipaFn = unsafe extern "C" fn(VkPtr, *const c_char) -> VkPtr;
type GdpaFn = unsafe extern "C" fn(VkPtr, *const c_char) -> VkPtr;

#[repr(C)]
struct HwVulkanDevice {
    common: HwDevice,
    enum_inst_ext: VkPtr,
    create_instance: Option<unsafe extern "C" fn(*const VkInstanceCreateInfo, VkPtr, *mut VkPtr) -> VkResult>,
    get_instance_proc_addr: Option<GipaFn>,
}

#[repr(C)]
struct VkApplicationInfo {
    s_type: i32,
    p_next: *const c_void,
    p_application_name: *const c_char,
    application_version: u32,
    p_engine_name: *const c_char,
    engine_version: u32,
    api_version: u32,
}
#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    p_application_info: *const VkApplicationInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
}
#[repr(C)]
struct VkDeviceQueueCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
    queue_count: u32,
    p_queue_priorities: *const f32,
}
#[repr(C)]
struct VkDeviceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_create_info_count: u32,
    p_queue_create_infos: *const VkDeviceQueueCreateInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
    p_enabled_features: *const c_void,
}
#[repr(C)]
struct VkMemoryType {
    property_flags: u32,
    heap_index: u32,
}
#[repr(C)]
struct VkMemoryHeap {
    size: u64,
    flags: u32,
}
#[repr(C)]
struct VkPhysicalDeviceMemoryProperties {
    memory_type_count: u32,
    memory_types: [VkMemoryType; 32],
    memory_heap_count: u32,
    memory_heaps: [VkMemoryHeap; 16],
}
#[repr(C)]
struct VkExtent3D {
    width: u32,
    height: u32,
    depth: u32,
}
#[repr(C)]
struct VkOffset3D {
    x: i32,
    y: i32,
    z: i32,
}
#[repr(C)]
struct VkExternalMemoryImageCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    handle_types: u32,
}
#[repr(C)]
struct VkImageCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    image_type: i32,
    format: i32,
    extent: VkExtent3D,
    mip_levels: u32,
    array_layers: u32,
    samples: i32,
    tiling: i32,
    usage: u32,
    sharing_mode: i32,
    queue_family_index_count: u32,
    p_queue_family_indices: *const u32,
    initial_layout: i32,
}
#[repr(C)]
struct VkMemoryRequirements {
    size: u64,
    alignment: u64,
    memory_type_bits: u32,
}
#[repr(C)]
struct VkMemoryDedicatedAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    image: VkHandle,
    buffer: VkHandle,
}
#[repr(C)]
struct VkImportMemoryFdInfoKHR {
    s_type: i32,
    p_next: *const c_void,
    handle_type: u32,
    fd: c_int,
}
#[repr(C)]
struct VkImportAndroidHardwareBufferInfoANDROID {
    s_type: i32,
    p_next: *const c_void,
    buffer: VkPtr,
}
#[repr(C)]
struct VkMemoryAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    allocation_size: u64,
    memory_type_index: u32,
}
#[repr(C)]
struct VkCommandPoolCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
}
#[repr(C)]
struct VkCommandBufferAllocateInfo {
    s_type: i32,
    p_next: *const c_void,
    command_pool: VkHandle,
    level: i32,
    command_buffer_count: u32,
}
#[repr(C)]
struct VkCommandBufferBeginInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
    p_inheritance_info: *const c_void,
}
#[repr(C)]
struct VkImageSubresourceRange {
    aspect_mask: u32,
    base_mip_level: u32,
    level_count: u32,
    base_array_layer: u32,
    layer_count: u32,
}
#[repr(C)]
struct VkImageMemoryBarrier {
    s_type: i32,
    p_next: *const c_void,
    src_access_mask: u32,
    dst_access_mask: u32,
    old_layout: i32,
    new_layout: i32,
    src_queue_family_index: u32,
    dst_queue_family_index: u32,
    image: VkHandle,
    subresource_range: VkImageSubresourceRange,
}
#[repr(C)]
struct VkImageSubresourceLayers {
    aspect_mask: u32,
    mip_level: u32,
    base_array_layer: u32,
    layer_count: u32,
}
#[repr(C)]
struct VkImageCopy {
    src_subresource: VkImageSubresourceLayers,
    src_offset: VkOffset3D,
    dst_subresource: VkImageSubresourceLayers,
    dst_offset: VkOffset3D,
    extent: VkExtent3D,
}
#[repr(C)]
struct VkFenceCreateInfo {
    s_type: i32,
    p_next: *const c_void,
    flags: u32,
}
#[repr(C)]
struct VkSubmitInfo {
    s_type: i32,
    p_next: *const c_void,
    wait_semaphore_count: u32,
    p_wait_semaphores: *const VkHandle,
    p_wait_dst_stage_mask: *const u32,
    command_buffer_count: u32,
    p_command_buffers: *const VkPtr,
    signal_semaphore_count: u32,
    p_signal_semaphores: *const VkHandle,
}

unsafe fn dproc<T>(gdpa: GdpaFn, dev: VkPtr, name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let p = gdpa(dev, c.as_ptr());
    if p.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&p))
    }
}

struct AhbTarget {
    ahb: VkPtr,
    image: VkHandle,
    memory: VkHandle,
    cmd: VkPtr,
    fence: VkHandle,
    submitted: bool,
    width: u32,
    height: u32,
}

struct CachedDmabuf {
    image: VkHandle,
    memory: VkHandle,
    width: u32,
    height: u32,
    vk_fmt: i32,
}

pub struct TurnipBridge {
    _lib: VkPtr,
    inst: VkPtr,
    dev: VkPtr,
    queue: VkPtr,
    pool: VkHandle,
    mem_props: VkPhysicalDeviceMemoryProperties,
    targets: Vec<AhbTarget>,
    target_idx: usize,
    target_dims: (u32, u32),
    cache: HashMap<u64, CachedDmabuf>,
    cache_hits: u64,
    cache_misses: u64,
    wait_ns_sum: u128,
    submit_ns_sum: u128,
    copy_count: u64,
    fps_count: u64,
    fps_start: std::time::Instant,
    logged: bool,

    destroy_instance: unsafe extern "C" fn(VkPtr, VkPtr),
    destroy_device: unsafe extern "C" fn(VkPtr, VkPtr),
    destroy_command_pool: unsafe extern "C" fn(VkPtr, VkHandle, VkPtr),
    alloc_cmds: unsafe extern "C" fn(VkPtr, *const VkCommandBufferAllocateInfo, *mut VkPtr) -> VkResult,
    create_fence: unsafe extern "C" fn(VkPtr, *const VkFenceCreateInfo, VkPtr, *mut VkHandle) -> VkResult,
    destroy_fence: unsafe extern "C" fn(VkPtr, VkHandle, VkPtr),
    wait_for_fences: unsafe extern "C" fn(VkPtr, u32, *const VkHandle, u32, u64) -> VkResult,
    reset_fences: unsafe extern "C" fn(VkPtr, u32, *const VkHandle) -> VkResult,
    create_image: unsafe extern "C" fn(VkPtr, *const VkImageCreateInfo, VkPtr, *mut VkHandle) -> VkResult,
    destroy_image: unsafe extern "C" fn(VkPtr, VkHandle, VkPtr),
    get_image_mem_req: unsafe extern "C" fn(VkPtr, VkHandle, *mut VkMemoryRequirements),
    allocate_memory: unsafe extern "C" fn(VkPtr, *const VkMemoryAllocateInfo, VkPtr, *mut VkHandle) -> VkResult,
    free_memory: unsafe extern "C" fn(VkPtr, VkHandle, VkPtr),
    bind_image_memory: unsafe extern "C" fn(VkPtr, VkHandle, VkHandle, u64) -> VkResult,
    reset_cmd: unsafe extern "C" fn(VkPtr, u32) -> VkResult,
    begin_cmd: unsafe extern "C" fn(VkPtr, *const VkCommandBufferBeginInfo) -> VkResult,
    end_cmd: unsafe extern "C" fn(VkPtr) -> VkResult,
    cmd_barrier: unsafe extern "C" fn(
        VkPtr, u32, u32, u32,
        u32, VkPtr, u32, VkPtr,
        u32, *const VkImageMemoryBarrier,
    ),
    cmd_copy_image: unsafe extern "C" fn(VkPtr, VkHandle, i32, VkHandle, i32, u32, *const VkImageCopy),
    queue_submit: unsafe extern "C" fn(VkPtr, u32, *const VkSubmitInfo, VkHandle) -> VkResult,
    queue_wait_idle: unsafe extern "C" fn(VkPtr) -> VkResult,
}

unsafe impl Send for TurnipBridge {}

impl Drop for TurnipBridge {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.queue_wait_idle)(self.queue);
            for (_, entry) in self.cache.drain() {
                (self.destroy_image)(self.dev, entry.image, ptr::null_mut());
                (self.free_memory)(self.dev, entry.memory, ptr::null_mut());
            }
            for t in self.targets.drain(..) {
                (self.destroy_fence)(self.dev, t.fence, ptr::null_mut());
                (self.destroy_image)(self.dev, t.image, ptr::null_mut());
                (self.free_memory)(self.dev, t.memory, ptr::null_mut());
                AHardwareBuffer_release(t.ahb);
            }
            (self.destroy_command_pool)(self.dev, self.pool, ptr::null_mut());
            (self.destroy_device)(self.dev, ptr::null_mut());
            (self.destroy_instance)(self.inst, ptr::null_mut());
        }
    }
}

impl TurnipBridge {
    pub fn open() -> Option<Self> {
        unsafe {
            let mut candidates: Vec<String> = Vec::new();
            if let Ok(p) = std::env::var("MVP_TURNIP_PATH") {
                candidates.push(p);
            }
            candidates.push("libvulkan_turnip.so".into());
            candidates.push("/data/user/0/dev.mvp/files/bin/libvulkan_turnip.so".into());
            candidates.push("/data/local/tmp/vulkan.ad07xx.so".into());
            let mut lib = ptr::null_mut();
            let mut loaded_from = String::new();
            for p in &candidates {
                let Ok(c) = CString::new(p.as_str()) else { continue };
                let h = dlopen(c.as_ptr(), 2 /* RTLD_NOW */);
                if !h.is_null() {
                    lib = h;
                    loaded_from = p.clone();
                    break;
                } else {
                    let err = dlerror();
                    let msg = if err.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(err).to_string_lossy().into_owned()
                    };
                    log::warn!("MvpVk: dlopen({p}) failed: {msg}");
                }
            }
            if lib.is_null() {
                log::warn!("MvpVk: libvulkan_turnip.so not found");
                return None;
            }
            let hmi_sym = CString::new("HMI").ok()?;
            let hmi = dlsym(lib, hmi_sym.as_ptr()) as *const HwModule;
            if hmi.is_null() || (*hmi).methods.is_null() {
                log::warn!("MvpVk: HMI symbol missing in {loaded_from}");
                return None;
            }
            let open_fn = (*(*hmi).methods).open?;
            let vk0 = CString::new("vk0").ok()?;
            let mut raw_dev: *mut HwDevice = ptr::null_mut();
            if open_fn(hmi, vk0.as_ptr(), &mut raw_dev) != 0 || raw_dev.is_null() {
                log::warn!("MvpVk: HAL open(vk0) failed");
                return None;
            }
            let vkhal = raw_dev as *mut HwVulkanDevice;
            let create_inst = (*vkhal).create_instance?;
            let gipa = (*vkhal).get_instance_proc_addr?;

            let app = VkApplicationInfo {
                s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
                p_next: ptr::null(),
                p_application_name: ptr::null(),
                application_version: 0,
                p_engine_name: ptr::null(),
                engine_version: 0,
                api_version: (1 << 22) | (3 << 12),
            };
            let ici = VkInstanceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                p_application_info: &app,
                enabled_layer_count: 0,
                pp_enabled_layer_names: ptr::null(),
                enabled_extension_count: 0,
                pp_enabled_extension_names: ptr::null(),
            };
            let mut inst: VkPtr = ptr::null_mut();
            if create_inst(&ici, ptr::null_mut(), &mut inst) != VK_SUCCESS {
                log::warn!("MvpVk: vkCreateInstance failed");
                return None;
            }

            let enum_devs: unsafe extern "C" fn(VkPtr, *mut u32, *mut VkPtr) -> VkResult =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkEnumeratePhysicalDevices").unwrap().as_ptr()));
            let get_mem: unsafe extern "C" fn(VkPtr, *mut VkPhysicalDeviceMemoryProperties) =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkGetPhysicalDeviceMemoryProperties").unwrap().as_ptr()));
            let get_props: unsafe extern "C" fn(VkPtr, *mut u8) =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkGetPhysicalDeviceProperties").unwrap().as_ptr()));
            let create_dev: unsafe extern "C" fn(VkPtr, *const VkDeviceCreateInfo, VkPtr, *mut VkPtr) -> VkResult =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkCreateDevice").unwrap().as_ptr()));
            let gdpa: GdpaFn =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkGetDeviceProcAddr").unwrap().as_ptr()));
            let destroy_instance: unsafe extern "C" fn(VkPtr, VkPtr) =
                std::mem::transmute_copy(&gipa(inst, CString::new("vkDestroyInstance").unwrap().as_ptr()));

            let mut count = 1u32;
            let mut gpu: VkPtr = ptr::null_mut();
            if enum_devs(inst, &mut count, &mut gpu) != VK_SUCCESS || count == 0 || gpu.is_null() {
                log::warn!("MvpVk: no physical devices");
                destroy_instance(inst, ptr::null_mut());
                return None;
            }
            let mut props_buf = [0u8; 1024];
            get_props(gpu, props_buf.as_mut_ptr());
            let name = CStr::from_ptr(props_buf.as_ptr().add(20).cast::<c_char>())
                .to_string_lossy()
                .into_owned();
            let mut mem_props = std::mem::zeroed::<VkPhysicalDeviceMemoryProperties>();
            get_mem(gpu, &mut mem_props);

            let ext1 = CString::new("VK_KHR_external_memory_fd").unwrap();
            let ext2 = CString::new("VK_EXT_external_memory_dma_buf").unwrap();
            let ext3 = CString::new("VK_ANDROID_external_memory_android_hardware_buffer").unwrap();
            let ext4 = CString::new("VK_KHR_dedicated_allocation").unwrap();
            let ext5 = CString::new("VK_KHR_get_memory_requirements2").unwrap();
            let exts = [
                ext1.as_ptr(),
                ext2.as_ptr(),
                ext3.as_ptr(),
                ext4.as_ptr(),
                ext5.as_ptr(),
            ];
            let prio = 1.0f32;
            let qci = VkDeviceQueueCreateInfo {
                s_type: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                queue_family_index: 0,
                queue_count: 1,
                p_queue_priorities: &prio,
            };
            let dci = VkDeviceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                queue_create_info_count: 1,
                p_queue_create_infos: &qci,
                enabled_layer_count: 0,
                pp_enabled_layer_names: ptr::null(),
                enabled_extension_count: exts.len() as u32,
                pp_enabled_extension_names: exts.as_ptr(),
                p_enabled_features: ptr::null(),
            };
            let mut dev: VkPtr = ptr::null_mut();
            let rc = create_dev(gpu, &dci, ptr::null_mut(), &mut dev);
            if rc != VK_SUCCESS {
                log::warn!("MvpVk: vkCreateDevice failed rc={rc}");
                destroy_instance(inst, ptr::null_mut());
                return None;
            }

            let get_queue: unsafe extern "C" fn(VkPtr, u32, u32, *mut VkPtr) =
                dproc(gdpa, dev, "vkGetDeviceQueue")?;
            let create_pool: unsafe extern "C" fn(VkPtr, *const VkCommandPoolCreateInfo, VkPtr, *mut VkHandle) -> VkResult =
                dproc(gdpa, dev, "vkCreateCommandPool")?;
            let alloc_cmds: unsafe extern "C" fn(VkPtr, *const VkCommandBufferAllocateInfo, *mut VkPtr) -> VkResult =
                dproc(gdpa, dev, "vkAllocateCommandBuffers")?;

            let mut queue: VkPtr = ptr::null_mut();
            get_queue(dev, 0, 0, &mut queue);

            let pci = VkCommandPoolCreateInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
                p_next: ptr::null(),
                flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
                queue_family_index: 0,
            };
            let mut pool = VK_NULL;
            if create_pool(dev, &pci, ptr::null_mut(), &mut pool) != VK_SUCCESS {
                return None;
            }

            log::info!("MvpVk: Turnip ready ({name}) from {loaded_from} (async 3x AHB + VkFence)");
            Some(Self {
                _lib: lib,
                inst,
                dev,
                queue,
                pool,
                mem_props,
                targets: Vec::new(),
                target_idx: 0,
                target_dims: (0, 0),
                cache: HashMap::new(),
                cache_hits: 0,
                cache_misses: 0,
                wait_ns_sum: 0,
                submit_ns_sum: 0,
                copy_count: 0,
                fps_count: 0,
                fps_start: std::time::Instant::now(),
                logged: false,
                destroy_instance,
                destroy_device: dproc(gdpa, dev, "vkDestroyDevice")?,
                destroy_command_pool: dproc(gdpa, dev, "vkDestroyCommandPool")?,
                alloc_cmds,
                create_fence: dproc(gdpa, dev, "vkCreateFence")?,
                destroy_fence: dproc(gdpa, dev, "vkDestroyFence")?,
                wait_for_fences: dproc(gdpa, dev, "vkWaitForFences")?,
                reset_fences: dproc(gdpa, dev, "vkResetFences")?,
                create_image: dproc(gdpa, dev, "vkCreateImage")?,
                destroy_image: dproc(gdpa, dev, "vkDestroyImage")?,
                get_image_mem_req: dproc(gdpa, dev, "vkGetImageMemoryRequirements")?,
                allocate_memory: dproc(gdpa, dev, "vkAllocateMemory")?,
                free_memory: dproc(gdpa, dev, "vkFreeMemory")?,
                bind_image_memory: dproc(gdpa, dev, "vkBindImageMemory")?,
                reset_cmd: dproc(gdpa, dev, "vkResetCommandBuffer")?,
                begin_cmd: dproc(gdpa, dev, "vkBeginCommandBuffer")?,
                end_cmd: dproc(gdpa, dev, "vkEndCommandBuffer")?,
                cmd_barrier: dproc(gdpa, dev, "vkCmdPipelineBarrier")?,
                cmd_copy_image: dproc(gdpa, dev, "vkCmdCopyImage")?,
                queue_submit: dproc(gdpa, dev, "vkQueueSubmit")?,
                queue_wait_idle: dproc(gdpa, dev, "vkQueueWaitIdle")?,
            })
        }
    }

    fn find_mem_type(&self, bits: u32, flags: u32) -> Option<u32> {
        for i in 0..self.mem_props.memory_type_count {
            if (bits & (1 << i)) != 0
                && (self.mem_props.memory_types[i as usize].property_flags & flags) == flags
            {
                return Some(i);
            }
        }
        for i in 0..self.mem_props.memory_type_count {
            if (bits & (1 << i)) != 0 {
                return Some(i);
            }
        }
        None
    }

    unsafe fn ensure_target(&mut self, w: u32, h: u32) -> Option<usize> {
        if self.target_dims != (w, h) || self.targets.is_empty() {
            let _ = (self.queue_wait_idle)(self.queue);
            for old in self.targets.drain(..) {
                (self.destroy_fence)(self.dev, old.fence, ptr::null_mut());
                (self.destroy_image)(self.dev, old.image, ptr::null_mut());
                (self.free_memory)(self.dev, old.memory, ptr::null_mut());
                AHardwareBuffer_release(old.ahb);
            }
            self.target_dims = (w, h);
            self.target_idx = 0;
            for _ in 0..POOL_SLOTS {
                let desc = AHardwareBufferDesc {
                    width: w,
                    height: h,
                    layers: 1,
                    format: AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM,
                    usage: AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE | AHARDWAREBUFFER_USAGE_GPU_FRAMEBUFFER,
                    stride: 0,
                    rfu0: 0,
                    rfu1: 0,
                };
                let mut ahb: VkPtr = ptr::null_mut();
                let rc = AHardwareBuffer_allocate(&desc, &mut ahb);
                if rc != 0 || ahb.is_null() {
                    log::warn!("MvpVk: AHardwareBuffer_allocate({w}x{h}) failed rc={rc}");
                    return None;
                }
                let ext = VkExternalMemoryImageCreateInfo {
                    s_type: VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
                    p_next: ptr::null(),
                    handle_types: VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID,
                };
                let ici = VkImageCreateInfo {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
                    p_next: (&ext as *const VkExternalMemoryImageCreateInfo).cast(),
                    flags: 0,
                    image_type: VK_IMAGE_TYPE_2D,
                    format: VK_FORMAT_R8G8B8A8_UNORM,
                    extent: VkExtent3D { width: w, height: h, depth: 1 },
                    mip_levels: 1,
                    array_layers: 1,
                    samples: VK_SAMPLE_COUNT_1_BIT,
                    tiling: VK_IMAGE_TILING_OPTIMAL,
                    usage: VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
                    sharing_mode: 0,
                    queue_family_index_count: 0,
                    p_queue_family_indices: ptr::null(),
                    initial_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                };
                let mut image = VK_NULL;
                if (self.create_image)(self.dev, &ici, ptr::null_mut(), &mut image) != VK_SUCCESS {
                    AHardwareBuffer_release(ahb);
                    return None;
                }
                let mut req = std::mem::zeroed::<VkMemoryRequirements>();
                (self.get_image_mem_req)(self.dev, image, &mut req);
                let ded = VkMemoryDedicatedAllocateInfo {
                    s_type: VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO,
                    p_next: ptr::null(),
                    image,
                    buffer: VK_NULL,
                };
                let imp = VkImportAndroidHardwareBufferInfoANDROID {
                    s_type: VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID,
                    p_next: (&ded as *const VkMemoryDedicatedAllocateInfo).cast(),
                    buffer: ahb,
                };
                let mai = VkMemoryAllocateInfo {
                    s_type: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                    p_next: (&imp as *const VkImportAndroidHardwareBufferInfoANDROID).cast(),
                    allocation_size: req.size,
                    memory_type_index: self.find_mem_type(req.memory_type_bits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)?,
                };
                let mut memory = VK_NULL;
                let rc = (self.allocate_memory)(self.dev, &mai, ptr::null_mut(), &mut memory);
                if rc != VK_SUCCESS {
                    log::warn!("MvpVk: import AHB memory failed rc={rc}");
                    (self.destroy_image)(self.dev, image, ptr::null_mut());
                    AHardwareBuffer_release(ahb);
                    return None;
                }
                let _ = (self.bind_image_memory)(self.dev, image, memory, 0);
                let cbai = VkCommandBufferAllocateInfo {
                    s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                    p_next: ptr::null(),
                    command_pool: self.pool,
                    level: 0,
                    command_buffer_count: 1,
                };
                let mut cmd: VkPtr = ptr::null_mut();
                if (self.alloc_cmds)(self.dev, &cbai, &mut cmd) != VK_SUCCESS {
                    (self.destroy_image)(self.dev, image, ptr::null_mut());
                    (self.free_memory)(self.dev, memory, ptr::null_mut());
                    AHardwareBuffer_release(ahb);
                    return None;
                }
                let fci = VkFenceCreateInfo {
                    s_type: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
                    p_next: ptr::null(),
                    flags: VK_FENCE_CREATE_SIGNALED_BIT,
                };
                let mut fence = VK_NULL;
                if (self.create_fence)(self.dev, &fci, ptr::null_mut(), &mut fence) != VK_SUCCESS {
                    (self.destroy_image)(self.dev, image, ptr::null_mut());
                    (self.free_memory)(self.dev, memory, ptr::null_mut());
                    AHardwareBuffer_release(ahb);
                    return None;
                }
                self.targets.push(AhbTarget { ahb, image, memory, cmd, fence, submitted: false, width: w, height: h });
            }
        }
        let idx = self.target_idx % self.targets.len();
        self.target_idx = idx + 1;
        Some(idx)
    }

    pub fn evict(&mut self, key: u64) {
        if let Some(entry) = self.cache.remove(&key) {
            unsafe {
                let _ = (self.queue_wait_idle)(self.queue);
                (self.destroy_image)(self.dev, entry.image, ptr::null_mut());
                (self.free_memory)(self.dev, entry.memory, ptr::null_mut());
            }
            log::info!("MvpVk: evicted cached dmabuf key={key} (remaining={})", self.cache.len());
        }
    }

    pub fn clear_cache(&mut self) {
        if self.cache.is_empty() {
            return;
        }
        let n = self.cache.len();
        unsafe {
            let _ = (self.queue_wait_idle)(self.queue);
            for (_, entry) in self.cache.drain() {
                (self.destroy_image)(self.dev, entry.image, ptr::null_mut());
                (self.free_memory)(self.dev, entry.memory, ptr::null_mut());
            }
        }
        log::info!(
            "MvpVk: cleared {n} cached dmabuf(s) (hits={} misses={})",
            self.cache_hits,
            self.cache_misses
        );
    }

    /// Imports `dmabuf` zero-copy into Turnip (cached by `key`), GPU-copies it to an
    /// `AHardwareBuffer`, and returns `(ahb_ptr, swap_rb)`.
    pub fn copy_dmabuf_to_ahb(&mut self, key: u64, dmabuf: &Dmabuf) -> Option<(VkPtr, bool)> {
        let fmt = dmabuf.format();
        let size = dmabuf.size();
        let (w, h) = (size.w as u32, size.h as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let (vk_fmt, swap_rb) = match fmt.code {
            Fourcc::Abgr8888 | Fourcc::Xbgr8888 => (VK_FORMAT_R8G8B8A8_UNORM, false),
            Fourcc::Argb8888 | Fourcc::Xrgb8888 => (VK_FORMAT_B8G8R8A8_UNORM, false),
            _ => return None,
        };

        unsafe {
            // Check cache hit; invalidate if dimensions or format changed.
            let stale = self
                .cache
                .get(&key)
                .is_some_and(|e| e.width != w || e.height != h || e.vk_fmt != vk_fmt);
            if stale {
                self.evict(key);
            }
            let src_img = if let Some(entry) = self.cache.get(&key) {
                self.cache_hits += 1;
                if self.cache_hits == 1 || self.cache_hits % 240 == 0 {
                    log::info!(
                        "MvpVk: dmabuf cache hit #{} (misses={} cached={})",
                        self.cache_hits,
                        self.cache_misses,
                        self.cache.len()
                    );
                }
                entry.image
            } else {
                let handle = dmabuf.handles().next()?;
                let dup_fd = dup(handle.as_raw_fd());
                if dup_fd < 0 {
                    return None;
                }
                let ext = VkExternalMemoryImageCreateInfo {
                    s_type: VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
                    p_next: ptr::null(),
                    handle_types: VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
                };
                let ici = VkImageCreateInfo {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
                    p_next: (&ext as *const VkExternalMemoryImageCreateInfo).cast(),
                    flags: 0,
                    image_type: VK_IMAGE_TYPE_2D,
                    format: vk_fmt,
                    extent: VkExtent3D { width: w, height: h, depth: 1 },
                    mip_levels: 1,
                    array_layers: 1,
                    samples: VK_SAMPLE_COUNT_1_BIT,
                    tiling: VK_IMAGE_TILING_LINEAR,
                    usage: VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
                    sharing_mode: 0,
                    queue_family_index_count: 0,
                    p_queue_family_indices: ptr::null(),
                    initial_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                };
                let mut img = VK_NULL;
                if (self.create_image)(self.dev, &ici, ptr::null_mut(), &mut img) != VK_SUCCESS {
                    close(dup_fd);
                    return None;
                }
                let mut req = std::mem::zeroed::<VkMemoryRequirements>();
                (self.get_image_mem_req)(self.dev, img, &mut req);
                let imp = VkImportMemoryFdInfoKHR {
                    s_type: VK_STRUCTURE_TYPE_IMPORT_MEMORY_FD_INFO_KHR,
                    p_next: ptr::null(),
                    handle_type: VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
                    fd: dup_fd,
                };
                let mai = VkMemoryAllocateInfo {
                    s_type: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                    p_next: (&imp as *const VkImportMemoryFdInfoKHR).cast(),
                    allocation_size: req.size,
                    memory_type_index: match self.find_mem_type(req.memory_type_bits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT) {
                        Some(i) => i,
                        None => {
                            close(dup_fd);
                            (self.destroy_image)(self.dev, img, ptr::null_mut());
                            return None;
                        }
                    },
                };
                let mut mem = VK_NULL;
                let rc = (self.allocate_memory)(self.dev, &mai, ptr::null_mut(), &mut mem);
                if rc != VK_SUCCESS {
                    log::warn!("MvpVk: dmabuf import allocate failed rc={rc}");
                    close(dup_fd);
                    (self.destroy_image)(self.dev, img, ptr::null_mut());
                    return None;
                }
                // On success, Vulkan owns dup_fd.
                let _ = (self.bind_image_memory)(self.dev, img, mem, 0);
                self.cache_misses += 1;
                log::info!(
                    "MvpVk: dmabuf cache miss #{} key={key} ({w}x{h} fmt={:?})",
                    self.cache_misses,
                    fmt.code
                );
                self.cache.insert(key, CachedDmabuf { image: img, memory: mem, width: w, height: h, vk_fmt });
                img
            };

            let Some(slot_idx) = self.ensure_target(w, h) else {
                return None;
            };
            let (dst_img, dst_ahb, cmd, fence, was_submitted) = {
                let s = &self.targets[slot_idx];
                (s.image, s.ahb, s.cmd, s.fence, s.submitted)
            };
            let t_wait = std::time::Instant::now();
            if was_submitted {
                let _ = (self.wait_for_fences)(self.dev, 1, &fence, 1, 50_000_000);
            }
            let wait_ns = t_wait.elapsed().as_nanos();
            let _ = (self.reset_fences)(self.dev, 1, &fence);
            let t_sub = std::time::Instant::now();

            let range = VkImageSubresourceRange {
                aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let _ = (self.reset_cmd)(cmd, 0);
            let bi = VkCommandBufferBeginInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                p_next: ptr::null(),
                flags: 1, // ONE_TIME_SUBMIT
                p_inheritance_info: ptr::null(),
            };
            let _ = (self.begin_cmd)(cmd, &bi);
            let barriers = [
                VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: 0,
                    dst_access_mask: VK_ACCESS_TRANSFER_READ_BIT,
                    old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                    new_layout: VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                    src_queue_family_index: u32::MAX,
                    dst_queue_family_index: u32::MAX,
                    image: src_img,
                    subresource_range: VkImageSubresourceRange { ..range },
                },
                VkImageMemoryBarrier {
                    s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                    p_next: ptr::null(),
                    src_access_mask: 0,
                    dst_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                    old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                    new_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                    src_queue_family_index: u32::MAX,
                    dst_queue_family_index: u32::MAX,
                    image: dst_img,
                    subresource_range: VkImageSubresourceRange { ..range },
                },
            ];
            (self.cmd_barrier)(
                cmd,
                VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                0,
                0, ptr::null_mut(), 0, ptr::null_mut(),
                2, barriers.as_ptr(),
            );
            let region = VkImageCopy {
                src_subresource: VkImageSubresourceLayers {
                    aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT, mip_level: 0, base_array_layer: 0, layer_count: 1,
                },
                src_offset: VkOffset3D { x: 0, y: 0, z: 0 },
                dst_subresource: VkImageSubresourceLayers {
                    aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT, mip_level: 0, base_array_layer: 0, layer_count: 1,
                },
                dst_offset: VkOffset3D { x: 0, y: 0, z: 0 },
                extent: VkExtent3D { width: w, height: h, depth: 1 },
            };
            (self.cmd_copy_image)(
                cmd,
                src_img, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                dst_img, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                1, &region,
            );
            let done_barrier = VkImageMemoryBarrier {
                s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                p_next: ptr::null(),
                src_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                dst_access_mask: 0,
                old_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                new_layout: VK_IMAGE_LAYOUT_GENERAL,
                src_queue_family_index: u32::MAX,
                dst_queue_family_index: u32::MAX,
                image: dst_img,
                subresource_range: range,
            };
            (self.cmd_barrier)(
                cmd,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                0,
                0, ptr::null_mut(), 0, ptr::null_mut(),
                1, &done_barrier,
            );
            let _ = (self.end_cmd)(cmd);
            let si = VkSubmitInfo {
                s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
                p_next: ptr::null(),
                wait_semaphore_count: 0,
                p_wait_semaphores: ptr::null(),
                p_wait_dst_stage_mask: ptr::null(),
                command_buffer_count: 1,
                p_command_buffers: &cmd,
                signal_semaphore_count: 0,
                p_signal_semaphores: ptr::null(),
            };
            let _ = (self.queue_submit)(self.queue, 1, &si, fence);
            self.targets[slot_idx].submitted = true;
            let submit_ns = t_sub.elapsed().as_nanos();
            self.wait_ns_sum += wait_ns;
            self.submit_ns_sum += submit_ns;
            self.copy_count += 1;
            self.fps_count += 1;
            let elapsed = self.fps_start.elapsed().as_secs_f64();
            if elapsed >= 1.0 {
                let fps = self.fps_count as f64 / elapsed;
                let avg_wait_us = self.wait_ns_sum / self.copy_count.max(1) as u128 / 1000;
                let avg_sub_us = self.submit_ns_sum / self.copy_count.max(1) as u128 / 1000;
                log::info!("MvpVk: FPS={fps:.1} wait={avg_wait_us}us submit={avg_sub_us}us ({w}x{h}, 3x AHB async)");
                self.wait_ns_sum = 0;
                self.submit_ns_sum = 0;
                self.copy_count = 0;
                self.fps_count = 0;
                self.fps_start = std::time::Instant::now();
            }

            if !self.logged {
                log::info!("MvpVk: zero-copy dmabuf->AHB active ({w}x{h} fmt={:?})", fmt.code);
                self.logged = true;
            }
            Some((dst_ahb, swap_rb))
        }
    }
}
