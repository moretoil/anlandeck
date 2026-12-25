# MVP 项目文件与目录说明

本文档说明 `e:\termux\mvp` 清理后的目录结构及各个文件的用途。

## 0. 项目文件树

```text
mvp/
├── Cargo.toml
├── Cargo.lock
├── settings.gradle.kts
├── .gitignore
├── README.md
├── FILES.md
│
├── wayland-core/
│   ├── Cargo.toml
│   ├── src/
│   │   ├── lib.rs
│   │   ├── state.rs
│   │   ├── render.rs
│   │   ├── vk_render.rs
│   │   └── audio.rs
│   └── shims/
│       ├── cutils_shim.c
│       ├── hardware_shim.c
│       └── sync_shim.c
│
├── app/
│   ├── build.gradle.kts
│   ├── src/main/
│   │   ├── AndroidManifest.xml
│   │   ├── java/dev/mvp/
│   │   │   └── CompositorBridge.kt
│   │   ├── assets/xkb/
│   │   │   ├── compat/mvp
│   │   │   ├── keycodes/mvp
│   │   │   ├── rules/evdev
│   │   │   ├── symbols/mvp
│   │   │   └── types/mvp
│   │   └── jniLibs/arm64-v8a/
│   │       ├── libcutils.so
│   │       ├── libhardware.so
│   │       ├── libsync.so
│   │       ├── libvulkan_turnip.so
│   │       └── libwayland_core.so
│   └── build/outputs/apk/debug/
│       ├── app-debug-arm64-v8a.apk
│       └── app-debug.apk
│
├── env.sh
├── setup-ubuntu.sh
├── build-xkbcommon.sh
├── build.sh
├── prepare-alpine.sh
├── deploy-alpine.ps1
├── prepare-alpine-arm64.sh
├── deploy-alpine-arm64.ps1
├── prepare-arch-arm64.sh
├── deploy-arch-arm64.ps1
├── build-angle-arm64.sh
├── build-niri-tablet-arm64.sh
├── niri-config.kdl
├── run-firefox.sh
├── vkwrap.c
├── client.sh
├── smoke.ps1
├── audio-test.ps1
│
├── shm-test.c
├── shm-test
├── shm-test-arm64
├── dmabuf-test.c
├── dmabuf-test-arm64
├── pcm-test.c
├── pcm-test-arm64
│
├── third_party/xkbcommon/
│   ├── arm64-v8a/{include,lib}/
│   └── x86_64/{include,lib}/
├── .tools/
│   ├── alpine/                         # x86_64 PRoot + Alpine 镜像
│   ├── alpine-arm64/                   # arm64-v8a Termux proot + Alpine 镜像
│   ├── turnip-r8/                      # Turnip v26.0.0 R8 原始驱动
│   ├── pcm-test                        # x86_64 音频测试二进制
│   ├── amazon-corretto-17.0.21.1.2-linux-x64/
│   ├── cmdline-tools/
│   ├── gradle-8.9/
│   └── sdk/
├── target/                             # Rust 编译缓存
├── .gradle/                            # Gradle 缓存
├── .kotlin/                            # Kotlin 缓存
├── build-tools/                        # Android SDK build-tools
├── platform-tools/                     # Android SDK platform-tools
└── licenses/                           # Android SDK licenses
```

## 1. 核心源码（Rust 合成器 + Android 壳）

| 路径 | 用途说明 |
|---|---|
| `Cargo.toml` / `Cargo.lock` | Rust Workspace 配置与依赖版本锁 |
| `wayland-core/Cargo.toml` | `wayland-core` crate 配置（Smithay 0.7 最小 `wayland_frontend` feature） |
| `wayland-core/src/lib.rs` | JNI 入口、`calloop` 主事件循环、`wayland-0` 监听与 `Window` 呈递调度（优先 Turnip `dmabuf` → GLES3 `AHardwareBuffer`，`wl_shm` 走 GLES3 硬件缩放，保留 CPU `ANativeWindow_lock` 回退） |
| `wayland-core/src/state.rs` | Smithay 协议实现：`wl_compositor`、`wl_shm`、`zwp_linux_dmabuf_v1`、`xdg_shell`、`wl_output`、`wl_seat`（指针/触控/键盘）、`zwp_text_input_v3`（中文输入法）、帧回调与 `wl_buffer` 销毁事件 |
| `wayland-core/src/render.rs` | EGL/GLES3 渲染后端：负责 `wl_shm` 纹理上传硬件缩放（120 FPS）及 `AHardwareBuffer` 零拷贝显示 |
| `wayland-core/src/vk_render.rs` | Turnip KGSL Vulkan 后端：通过 `HMI` 加载 `libvulkan_turnip.so`，导入客户端 `dmabuf` 并按 `wl_buffer` 缓存复用，GPU 拷贝至复用的 `AHardwareBuffer` |
| `wayland-core/src/audio.rs` | 独立音频线程：监听 `$XDG_RUNTIME_DIR/audio.sock`，接收 `S16LE 48kHz 2ch` PCM 并写入低延迟 `AAudio` 流（支持前后台暂停/恢复与断线重连） |
| `wayland-core/shims/cutils_shim.c` | 纯 NDK 开源最小 shim，提供 Turnip HAL 所需的 `property_get` 与空实现 `atrace_*` |
| `wayland-core/shims/hardware_shim.c` | 纯 NDK 开源最小 shim，提供 Turnip HAL 所需的 `hw_get_module` |
| `wayland-core/shims/sync_shim.c` | 纯 NDK 开源最小 shim，提供 Turnip HAL 所需的 `sync_wait` 与 `sync_merge` |
| `app/src/main/java/dev/mvp/CompositorBridge.kt` | Kotlin 桥接层 + `MainActivity` 极简启动器 UI（4 张卡片：`Foot 终端`、`Dmabuf 零拷贝测试`、`Shm 帧率测试`、`音频测试`）、`SurfaceView`、`Choreographer` VSync 驱动、`TerminalInput` 中文输入法及子进程生命周期管理 |
| `app/src/main/AndroidManifest.xml` | 应用权限（`INTERNET`）与全屏 Activity 声明 |
| `app/build.gradle.kts` / `settings.gradle.kts` | Android Gradle 构建配置（`minSdk=28`、`targetSdk=28`，确保免 Root 应用可执行 `files/` 下的 `proot` 与测试程序） |
| `app/src/main/assets/xkb/` | 随 APK 打包的极简美式 XKB 键位布局（供 Smithay 键盘初始化使用） |
| `app/src/main/jniLibs/arm64-v8a/` | 已编译打包的 `libwayland_core.so`、`libvulkan_turnip.so` 与 3 个最小 shim `.so` |
| `app/build/outputs/apk/debug/app-debug-arm64-v8a.apk` | 当前真机（MatePad 11 / `arm64-v8a`）Debug APK 产物 |
| `app/build/outputs/apk/debug/app-debug.apk` | 最近一次 `build.sh` 生成的默认 Debug APK |

## 2. 构建、环境与部署脚本

| 文件 | 用途说明 |
|---|---|
| `env.sh` | 统一设置 JDK、Gradle、Android SDK/NDK 路径及 `x86_64` / `arm64-v8a` 目标映射 |
| `setup-ubuntu.sh` | Ubuntu 环境首次安装依赖工具链的参考脚本 |
| `build-xkbcommon.sh` | 使用 `meson` + `ninja` 交叉编译精简静态库 `libxkbcommon.a` 到 `third_party/xkbcommon/<abi>/` |
| `build.sh` | 一键调用 `cargo-ndk` 编译 Rust `.so` 并执行 Gradle `assembleDebug` |
| `prepare-alpine.sh` / `deploy-alpine.ps1` | `x86_64`（MuMu 模拟器）PRoot + Alpine 镜像准备与部署脚本 |
| `prepare-alpine-arm64.sh` / `deploy-alpine-arm64.ps1` | `arm64-v8a`（真机）Termux 补丁版 `proot` + Alpine 3.22.8 镜像准备与一键部署脚本 |
| `prepare-arch-arm64.sh` / `deploy-arch-arm64.ps1` | `arm64-v8a` Arch Linux ARM（`glibc`）+ Turnip KGSL + 隔离 ANGLE（含自动编译 `/opt/angle/libvulkan.so.1`）准备与部署脚本 |
| `build-angle-arm64.sh` / `.github/workflows/build-angle-arm64.yml` | CI 交叉编译 `aarch64` Linux glibc + Wayland WSI + Vulkan 版 ANGLE 独立动态库脚本与工作流 |
| `build-niri-tablet-arm64.sh` / `.github/workflows/build-niri-tablet-arm64.yml` | CI 原生 ARM64 编译 `GGEZUS/niri-tablet` 补丁版 `niri` 的脚本与工作流 |
| `niri-config.kdl` | 嵌套 `niri-tablet` 默认配置（`output "winit" { scale 2.0 }`、3/4 指手势、自动拉起 `foot`、`Alt+B` 启动 Firefox） |
| `run-firefox.sh` | 原生 Wayland Firefox 启动脚本（`/dev/shm`、PRoot 沙箱/`glycin` 兼容、ANGLE/Turnip 零拷贝、Touch 密度） |
| `vkwrap.c` | 隔离编译至 `/opt/angle/libvulkan.so.1` 的轻量 Vulkan 转发封装，拦截 ANGLE 的 `dlopen` 查找并过滤 `VK_KHR_display` |
| `client.sh` | 应用私有目录内启动 PRoot + Alpine 客户端（默认启动 `foot`）的入口脚本，自动绑定 `run/wayland-0` 与 `audio.sock` 并加载 Termux `proot` `loader` / `LD_LIBRARY_PATH` |
| `smoke.ps1` / `audio-test.ps1` | MuMu 模拟器上的快速冒烟测试与音频测试脚本 |
| `README.md` | 构建、部署与真机排查说明（含 Phantom Process Killer 处理） |
| `.gitignore` | Git 忽略规则 |

## 3. 独立测试客户端（源码 + 预编译二进制）

| 文件 | 用途说明 |
|---|---|
| `shm-test.c` | 极简原生 Wayland `wl_shm` 测试客户端源码（彩条、移动白块、触控/键盘坐标与 FPS 打印） |
| `shm-test` / `shm-test-arm64` | 对应的 `x86_64` / `arm64-v8a` 预编译二进制 |
| `dmabuf-test.c` | 双缓冲 Turnip Vulkan `zwp_linux_dmabuf_v1` 零拷贝测试客户端源码（GPU 动态渐变清屏 + FPS 打印） |
| `dmabuf-test-arm64` | 对应的 `arm64-v8a` 预编译二进制 |
| `pcm-test.c` | 向 `audio.sock` 输出 440Hz 立体声正弦波的音频测试客户端源码 |
| `pcm-test-arm64` | 对应的 `arm64-v8a` 预编译二进制 |

## 4. 工具链与缓存目录

| 目录 | 用途说明 |
|---|---|
| `third_party/` | 已编译好的双架构静态库 `libxkbcommon.a` 与头文件 |
| `target/` | Rust / `cargo-ndk` 交叉编译增量缓存 |
| `.gradle/` / `.kotlin/` | Gradle 与 Kotlin 编译缓存 |
| `.tools/` | 本地精简工具链（JDK 17、Gradle 8.9、Android SDK）、已准备好的 `alpine/` 与 `alpine-arm64/` 镜像包、`turnip-r8/` 驱动原件及 `pcm-test`（`x86_64`） |
| `build-tools/` / `platform-tools/` / `licenses/` | Android SDK 组件目录 |
