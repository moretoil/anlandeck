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
