#!/system/bin/sh
set -eu
# run-as starts in the package data directory.
cd "$(dirname "$0")"
runtime="$PWD/run"
guest="/run/user/$(id -u)"
export PATH="$PWD/bin:/system/bin"
export PROOT_TMP_DIR="$PWD/tmp"
if [ -f "$PWD/bin/libtalloc.so.2" ]; then
    export LD_LIBRARY_PATH="$PWD/bin${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
if [ -x "$PWD/bin/loader" ]; then
    export PROOT_LOADER="$PWD/bin/loader"
fi
distro="alpine"
if [ "$#" -gt 0 ]; then
    case "$1" in
        alpine|arch) distro="$1"; shift ;;
        --distro=alpine|--distro=arch) distro="${1#--distro=}"; shift ;;
    esac
fi
if [ "$distro" = "arch" ]; then
    rootfs="$PWD/arch"
else
    rootfs="$PWD/rootfs"
fi
mkdir -p tmp "$rootfs$guest" "$rootfs/dev/shm"
chmod 700 tmp run
unset PROOT_NO_SECCOMP
attempt=0
while [ ! -S run/wayland-0 ]; do
    attempt=$((attempt + 1))
    if [ "$attempt" -ge 50 ]; then
        echo "Missing $PWD/run/wayland-0 (uid=$(id -u))" >&2
        exit 1
    fi
    sleep 0.1
done
if [ "$#" -eq 0 ]; then
    if [ "$distro" = "arch" ]; then
        set -- /usr/bin/foot -o workers=0 /bin/bash
    else
        set -- foot -o workers=0 -o font=DejaVuSansMono:size=14 /bin/sh
    fi
fi
if [ "$distro" = "arch" ] && [ -f "$rootfs/usr/share/vulkan/icd.d/turnip_kgsl_icd.json" ]; then
    set -- /usr/bin/env -i HOME=/root PATH=/usr/local/bin:/usr/bin:/bin XDG_RUNTIME_DIR="$guest" \
        WAYLAND_DISPLAY=wayland-0 WAYLAND_DEBUG="${WAYLAND_DEBUG:-0}" LANG=C.UTF-8 \
        VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json \
        GALLIUM_DRIVER=zink MESA_LOADER_DRIVER_OVERRIDE=zink "$@"
else
    set -- /usr/bin/env -i HOME=/root PATH=/usr/local/bin:/usr/bin:/bin XDG_RUNTIME_DIR="$guest" \
        WAYLAND_DISPLAY=wayland-0 WAYLAND_DEBUG="${WAYLAND_DEBUG:-0}" LANG=C.UTF-8 "$@"
fi
if [ -r /system/fonts/NotoSansCJK-Regular.ttc ]; then
    mkdir -p "$rootfs/usr/share/fonts/android"
    set -- -b /system/fonts:/usr/share/fonts/android "$@"
fi
exec proot -v "${PROOT_VERBOSE:-0}" -0 -r "$rootfs" -b /dev -b "$rootfs/dev/shm:/dev/shm" -b /proc -b /sys \
    -b "$runtime:$guest" -w /root "$@"
