# MuMu 上的 Wayland MVP

构建机使用 Linux 或 WSL、近期稳定 Rust、cargo-ndk、JDK 17、Gradle 8.9、
Android SDK 35 和 NDK r27。设置 ANDROID_HOME 和 ANDROID_NDK_HOME。
Ubuntu 24.04 首次安装执行 bash setup-ubuntu.sh。当前 Fedora WSL 使用
export ANDROID_HOME=/root/mvp-sdk 和 /opt/android-ndk/android-ndk-r27b。
在项目根目录执行下列命令。ARM64 两条命令均换用 arm64-v8a。
静态库及头文件位于 third_party/xkbcommon/<abi>/{lib,include}。

    bash build-xkbcommon.sh x86_64
    bash build.sh x86_64

Windows PowerShell 运行 adb devices 后选一个序列号。脚本安装调试包、启动并检查 socket。
安装调试 APK 后，在 x86_64 WSL 的 mvp 目录执行以下命令，生成离线镜像。

    bash prepare-alpine.sh

在 Windows PowerShell 的 mvp 目录执行以下命令。已有 files/rootfs 时只更新入口脚本并验证连接。

    ./deploy-alpine.ps1 -Serial 127.0.0.1:16384
    adb -s 127.0.0.1:16384 shell run-as dev.mvp sh files/client.sh

保持启动命令所在终端打开。输入 exit 可退出 foot。诊断协议时使用以下命令。

    adb -s 127.0.0.1:16384 shell run-as dev.mvp env PROOT_VERBOSE=1 sh files/client.sh wayland-info
    adb -s 127.0.0.1:16384 shell run-as dev.mvp env WAYLAND_DEBUG=1 sh files/client.sh

应用 UID 决定 /run/user 下的目录名。PRoot 将 files/run 绑定到该目录，
并设置 WAYLAND_DISPLAY=wayland-0。镜像包含 Alpine 3.22.8、foot、DejaVu 和 wayland-utils。
宿主预装软件包，镜像未配置外部 DNS。此流程在允许 run-as 执行私有文件和 ptrace 的
MuMu x86_64 上测试，使用静态 PRoot 5.5.0。未修改模拟器安全设置。

在 foot 中执行 stty size，另开一个 PowerShell 窗口执行以下命令。
每次更改后重新运行 stty size 和 wayland-info。原先有覆盖值时按记录恢复。

    adb -s 127.0.0.1:16384 shell wm size
    adb -s 127.0.0.1:16384 shell wm size 720x1280
    adb -s 127.0.0.1:16384 shell wm size reset

MuMu 横屏实测为 1600×900 → 1280×720 → 1600×900。
使用 14pt DejaVu Sans Mono 时终端行列数依次为 39×145、31×116、39×145。
当前使用 Choreographer 驱动单窗口 wl_shm 显示，提供指针、触控、基础美式键盘及 zwp_text_input_v3 输入法协议。

## 音频桥接（AAudio）

合成器启动时会在 `$XDG_RUNTIME_DIR/audio.sock`（即容器内 `/run/user/<uid>/audio.sock`）
监听单客户端 Unix Domain Socket，接收裸 `S16LE / 48000 Hz / 2ch` PCM 流并写入独立线程的
AAudio 低延迟播放流（应用退后台自动暂停，回前台恢复）。

最小发声验证（需先编译 `.tools/pcm-test`）：

    powershell -ExecutionPolicy Bypass -File ./audio-test.ps1 -Serial 127.0.0.1:16384 -Seconds 1

兼容标准 Linux 应用（PulseAudio）的接入示例：

    # 在容器内加载 pipe-sink 并通过 socat/nc 将 FIFO 转发到 audio.sock
    pactl load-module module-pipe-sink sink_name=mvp file=/tmp/mvp-audio.pcm format=s16le rate=48000 channels=2
    pactl set-default-sink mvp
    socat -u OPEN:/tmp/mvp-audio.pcm UNIX-CONNECT:$XDG_RUNTIME_DIR/audio.sock

    # 或直接用 parec 抓取默认 sink 的 monitor 转发到 audio.sock
    parec --format=s16le --rate=48000 --channels=2 --device=mvp.monitor | socat -u - UNIX-CONNECT:$XDG_RUNTIME_DIR/audio.sock

## 真机 `arm64-v8a` 部署与验证清单

1. **构建产物**（WSL）：
   - `bash build-xkbcommon.sh arm64-v8a` → `third_party/xkbcommon/arm64-v8a/lib/libxkbcommon.a`
   - `bash build.sh arm64-v8a` → `app/build/outputs/apk/debug/app-debug.apk`（已另存为 `app-debug-arm64-v8a.apk`）
   - `bash prepare-alpine-arm64.sh` → `.tools/alpine-arm64/{proot,alpine.tgz}`（如宿主无 `qemu-aarch64-static`，脚本会打包基础 minirootfs，连机后再装 `foot`）
   - `shm-test-arm64`、`pcm-test-arm64` 已用 NDK r27b 交叉编译为 `ARM aarch64` ELF。

2. **安装与部署**（Windows PowerShell）：
   - `adb devices` 确认真机序列号（如 `<serial>`），并核对 `adb -s <serial> shell getprop ro.product.cpu.abi` 为 `arm64-v8a`。
   - `adb -s <serial> install -r app/build/outputs/apk/debug/app-debug-arm64-v8a.apk`
   - `./deploy-alpine-arm64.ps1 -Serial <serial>`（推送 `client.sh`、`shm-test`、`pcm-test`、`proot` 与 `alpine.tgz`）。

3. **首测验证**：
   - 打开 `dev.mvp`：确认启动器中 `wayland-0 就绪` 和 `audio.sock 就绪`。
   - 点击 `Shm 帧率测试`：确认彩条色彩、触控坐标、60 FPS 和返回键正常。
   - 终端或 `audio-test`：若 `alpine.tgz` 为基础镜像，先在有网络时于容器内执行 `apk add --no-cache foot font-dejavu wayland-utils`（需配置 `resolv.conf`），再从启动器点击 `Foot 终端`。
   - 音频测试：可在真机上直接运行 `adb -s <serial> shell run-as dev.mvp env XDG_RUNTIME_DIR=/data/data/dev.mvp/files/run files/pcm-test 1` 验证 `AAudio` 发声。

4. **Android 12+ / HarmonyOS Phantom Process Killer 排查**：
   - 若 `PRoot` 子进程（如 `foot`）被系统无故杀掉（logcat 出现 `signal 9` / `Process ... killed`），检查并放宽上限：
     - `adb -s <serial> shell "/system/bin/device_config set_sync_disabled_for_tests persistent"`
     - `adb -s <serial> shell "/system/bin/device_config put activity_manager max_phantom_processes 2147483647"`
     - Android 12+/14 也可在开发者选项中开启「停用子进程限制」。
   - HarmonyOS / 国产 ROM 还需在电池管理中将 `dev.mvp` 设为「允许后台高耗电 / 不优化」。


## Arch Linux ARM（`glibc`）+ Turnip KGSL + ANGLE 零拷贝加速

除了默认 Alpine 环境外，`files/arch/` 并行提供 Arch Linux ARM（`glibc`）容器，用于跑通真实 Vulkan 与 OpenGL ES 3.2 3D 零拷贝应用：

- **部署与固化**：
  - WSL：`bash prepare-arch-arm64.sh`（将硬链接转为软链接并剔除 `/dev` 设备节点，生成 `.tools/arch-arm64/arch-android.tgz`）。
  - CI 构建 ANGLE：`build-angle-arm64.sh`（通过 `.github/workflows/build-angle-arm64.yml` 在 `ubuntu-latest` 交叉编译，导出 `angle-arm64-wayland-vulkan.tar.gz` 到 `.tools/angle-ci/`）。
  - Windows PowerShell：`./deploy-arch-arm64.ps1 -Serial <serial>`（自动部署 Arch rootfs、`turnip_kgsl_icd.json`、镜像源/PRoot 安全配置、`/opt/angle/` 隔离库，并在容器内自动用 `vkwrap.c` 编译 `/opt/angle/libvulkan.so.1`）。
- **为何需要 `vkwrap.c`**：ANGLE 通过 `dlopen("libvulkan.so.1")` + `dlsym` 动态解析 Vulkan，常规 `LD_PRELOAD` 无法拦截；在 `/opt/angle/` 下放置转发封装库 `libvulkan.so.1`（透传 `/usr/lib/libvulkan.so.1` 并过滤 `VK_KHR_display`）可避免 Turnip KGSL 初始化返回 `Internal Vulkan error (-3)`。
- **MatePad 11（`2560×1600 @ 120 Hz`）实测**：
  - `Arch vkcube (3D 零拷贝)`：`MvpVk` 异步 3× `AHardwareBuffer` + `VkFence`，稳定 **`120.0 FPS`**。
  - `Arch glmark2 (ANGLE)`：OpenGL ES 3.2 → ANGLE → Turnip Adreno 650 → `zwp_linux_dmabuf_v1`，**`glmark2 Score: 116`（`FPS: 117`, `8.619 ms`）**，`hits #960 / misses=4 / cached=3`，退出零泄漏。

## 嵌套 `niri-tablet` 平板桌面（多指手势 + 零拷贝）

- **CI 构建**：`build-niri-tablet-arm64.sh` + `.github/workflows/build-niri-tablet-arm64.yml`（在 `ubuntu-24.04-arm` 原生 ARM64 runner 上拉取 `GGEZUS/niri-tablet` 的 20 个补丁并基于 `niri-wm/niri` 对应 tag 编译，导出 `.tools/niri-tablet-ci/niri-tablet-arm64.tar.gz`）。
- **一键部署**：`./deploy-arch-arm64.ps1 -Serial <serial>` 会自动解压 `/opt/niri-tablet/`（保留 Arch 官方 `/usr/bin/niri` 作为回退）、拷贝 `niri-config.kdl` 到 `/root/.config/niri/config.kdl`，并在存在 `libdisplay-info.so.4` 时建立 `/usr/lib/libdisplay-info.so.1` 兼容软链接。
- **手势与输入链路**：
  - `wayland-core` 已实现原子 `wl_touch.frame` 批处理（`nativeOnTouchFrame()`），保证 3/4 指手势的并发触控槽位在同一帧送达；
  - `niri-config.kdl` 适配 MatePad 11（`output "winit" { scale 1.5 }`），启用 3 指横滑切列 / 3 指点击最大化 / 4 指点击总览（再点或点窗口退出）/ 4 指上下滑全屏与关闭窗口，未绑定边缘滑动以避开 HarmonyOS 边缘返回。
- **MatePad 11（`2560×1600 @ 120 Hz`）实测**：
  - `Arch niri-tablet` 卡片优先启动 `/opt/niri-tablet/niri`，走 `MvpVk: zero-copy dmabuf->AHB active (2560x1600 fmt=DrmFourcc(XR24))`（`misses=2 cached=2`，`wait=18–28us submit=128–135us`）；
  - 物理 3 指手势已正常捕获（`entering recognizing phase with 3 slots` / `multi-finger gesture owns the touch stream`），手势动画 **`87.5–90.8 FPS`**。

## 嵌套 `niri-tablet` 触控修正、IME 桥接与 `Firefox`

- **触控 Y 对齐与 `ACTION_UP` 清理**：
  - `build-niri-tablet-arm64.sh` 自动补丁 `niri v26.04`（`output.name() == "winit"` 使用 `Transform::Normal`）与 `smithay @ ff5fa7d`（`location.y / size.height`），`wl_touch` 与 `wl_pointer` 逐像素对齐，Firefox 标签页 `×` 一击关闭；
  - `wayland-core/src/state.rs` 已移除 `ACTION_UP` 时多余的 `t.motion(...)` 及触控双发 `wl_pointer` 拖拽模拟，保留纯 `wl_touch`（Firefox 单指平滑滚动不选中文字、标签页 `×` 一击关闭）。
- **嵌套 IME 桥接 + 手动 `⌨` 开关**：
  - `smithay` 补丁转发 `WindowEvent::Ime` 并放行无 `zwp_input_method_v2` 守护进程时的 `text_input_v3` 请求；`niri` 补丁同步 `text_input` 焦点并转发 `Preedit` / `Commit`（`with_active_text_input` 优先，兜底 `ti.enter() + with_focused_text_input` + `done(0)`），实测 `commit delivered=true has_focus=true`。
  - `CompositorBridge.kt` 已移除点击/焦点自动 `showSoftInput`，仅通过右上角 **`⌨` 按钮**手动弹出/收起微信输入法，避免误遮挡画面。
- **原生 Wayland `Firefox 162.0.2`**：
  - `client.sh` 补充 `-b "$rootfs/dev/shm:/dev/shm"`；
  - `run-firefox.sh` 注入 `GLYCIN_DISABLE_SANDBOX=i-know-the-risks`、`MOZ_SHM_NO_SEALS=1`、`MOZ_FAKE_NO_SANDBOX=1`、ANGLE-on-Vulkan 零拷贝环境，并自动写入 `browser.uidensity=2`（Touch 触控密度）；
  - `niri-config.kdl` 设为 `output "winit" { scale 2.0 }`（`1280×800` 逻辑视口）并绑定 `Alt+B` 启动 Firefox。
