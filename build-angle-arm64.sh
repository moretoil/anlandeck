#!/usr/bin/env bash
# Build standalone ANGLE (libEGL.so + libGLESv2.so) for Linux aarch64 glibc
# with Wayland WSI + Vulkan backend (for Turnip KGSL zero-copy on Android PRoot/Arch).
#
# Intended to run on a Linux CI runner (e.g., GitHub Actions ubuntu-24.04-arm or ubuntu-latest).
# Output: dist/angle-arm64-wayland-vulkan.tar.gz
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
WORK_DIR="${ANGLE_WORK_DIR:-$ROOT_DIR/.angle-build}"
OUT_TAR="$ROOT_DIR/dist/angle-arm64-wayland-vulkan.tar.gz"

mkdir -p "$WORK_DIR" "$ROOT_DIR/dist"
cd "$WORK_DIR"

echo "==> Checking host architecture: $(uname -m)"

# 1. Fetch depot_tools
if [[ ! -d depot_tools ]]; then
    git clone --depth 1 https://chromium.googlesource.com/chromium/tools/depot_tools.git
fi
export PATH="$WORK_DIR/depot_tools:$PATH"

# 2. Fetch ANGLE (shallow clone + sync)
if [[ ! -d angle ]]; then
    git clone --depth 1 https://chromium.googlesource.com/angle/angle.git
fi
cd angle
python3 scripts/bootstrap.py
gclient sync --no-history --shallow

# 3. Install Linux build dependencies if running as root or passwordless sudo
if [[ -f build/install-build-deps.sh ]]; then
    if [[ "$(id -u)" -eq 0 ]]; then
        ./build/install-build-deps.sh --no-prompt --no-chromeos-fonts || true
    elif command -v sudo >/dev/null 2>&1; then
        sudo ./build/install-build-deps.sh --no-prompt --no-chromeos-fonts || true
    fi
fi

# 4. Install arm64 sysroot when cross-compiling from x86_64
if [[ "$(uname -m)" != "aarch64" ]]; then
    echo "==> Cross-compiling from $(uname -m) to arm64; installing Debian arm64 sysroot"
    python3 build/linux/sysroot_scripts/install-sysroot.py --arch=arm64
fi

# 5. Configure GN for standalone glibc Wayland + Vulkan ANGLE
mkdir -p out/Release
cat > out/Release/args.gn <<'EOF'
target_os = "linux"
target_cpu = "arm64"
is_debug = false
is_component_build = false
symbol_level = 0

# Backends: Vulkan only (keeps build fast and libraries compact)
angle_enable_vulkan = true
angle_enable_gl = false
angle_enable_gles = false
angle_enable_null = false
angle_enable_swiftshader = false
angle_enable_d3d9 = false
angle_enable_d3d11 = false
angle_enable_metal = false

# Windowing: Wayland WSI only
angle_use_wayland = true
angle_use_x11 = false

# Build minimal standalone EGL / GLESv2 shared libraries
angle_build_tests = false
angle_build_all = false
angle_standalone = true
EOF

gn gen out/Release
echo "==> Building libEGL and libGLESv2..."
ninja -C out/Release libEGL libGLESv2

# 6. Stage and package outputs
STAGE="$WORK_DIR/stage/opt/angle"
rm -rf "$WORK_DIR/stage"
mkdir -p "$STAGE"

cp -v out/Release/libEGL.so "$STAGE/"
cp -v out/Release/libGLESv2.so "$STAGE/"
ln -sf libEGL.so "$STAGE/libEGL.so.1"
ln -sf libGLESv2.so "$STAGE/libGLESv2.so.2"

# Strip debug symbols if llvm-strip / strip is available
if command -v aarch64-linux-gnu-strip >/dev/null 2>&1; then
    aarch64-linux-gnu-strip --strip-unneeded "$STAGE/libEGL.so" "$STAGE/libGLESv2.so" || true
elif [[ "$(uname -m)" == "aarch64" ]] && command -v strip >/dev/null 2>&1; then
    strip --strip-unneeded "$STAGE/libEGL.so" "$STAGE/libGLESv2.so" || true
fi

cat > "$STAGE/README.txt" <<'EOF'
ANGLE standalone build (Linux aarch64 glibc, Wayland WSI + Vulkan backend)

Deploy into Arch Linux ARM container:
  tar -xzf angle-arm64-wayland-vulkan.tar.gz -C /
Verify dynamic dependencies inside container:
  ldd /opt/angle/libEGL.so
  ldd /opt/angle/libGLESv2.so
Run an OpenGL ES Wayland client via Turnip KGSL:
  LD_LIBRARY_PATH=/opt/angle \
  ANGLE_DEFAULT_PLATFORM=vulkan \
  VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json \
  glmark2-es2-wayland -b texture --fullscreen
EOF

echo "==> File & NEEDED check:"
file "$STAGE/libEGL.so" "$STAGE/libGLESv2.so" || true
if command -v readelf >/dev/null 2>&1; then
    readelf -d "$STAGE/libEGL.so" "$STAGE/libGLESv2.so" | grep -E "File:|NEEDED" || true
fi

tar -czf "$OUT_TAR" -C "$WORK_DIR/stage" opt
echo "==> Done: $OUT_TAR"
ls -lh "$OUT_TAR"
