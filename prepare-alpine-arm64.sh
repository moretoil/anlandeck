#!/usr/bin/env bash
# Prepare ARM64 (aarch64) Termux-patched PRoot (Android seccomp-safe) + Alpine 3.22.8 minirootfs.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .tools/alpine-arm64/termux
cd .tools/alpine-arm64

ALPINE_URL="https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/aarch64/alpine-minirootfs-3.22.8-aarch64.tar.gz"
TERMUX_POOL="https://packages.termux.dev/apt/termux-main/pool/main"
PROOT_DEB_URL="$TERMUX_POOL/p/proot/proot_5.1.107.105_aarch64.deb"
TALLOC_DEB_URL="$TERMUX_POOL/libt/libtalloc/libtalloc_2.6.0_aarch64.deb"
SHMEM_DEB_URL="$TERMUX_POOL/liba/libandroid-shmem/libandroid-shmem_0.7_aarch64.deb"

if [[ ! -f base.tgz ]]; then
    curl -fsSL "$ALPINE_URL" -o base.tgz
fi
echo "36091efacd083c1cf5a8c837272530bff4fc72db1fbfdef559f52de0d890bca4  base.tgz" | sha256sum -c -

# Download Termux-patched proot + runtime libs (fixes SIGSYS on Android 12+ seccomp-bpf).
[[ -f termux/proot.deb ]] || curl -fsSL "$PROOT_DEB_URL" -o termux/proot.deb
[[ -f termux/talloc.deb ]] || curl -fsSL "$TALLOC_DEB_URL" -o termux/talloc.deb
[[ -f termux/shmem.deb ]] || curl -fsSL "$SHMEM_DEB_URL" -o termux/shmem.deb

work=$(mktemp -d /tmp/mvp-alpine-arm64.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT

mkdir -p "$work/p" "$work/t" "$work/s" termux/out
ar x termux/proot.deb --output="$work/p" && tar xf "$work/p"/data.tar.* -C "$work/p"
ar x termux/talloc.deb --output="$work/t" && tar xf "$work/t"/data.tar.* -C "$work/t"
ar x termux/shmem.deb --output="$work/s" && tar xf "$work/s"/data.tar.* -C "$work/s"

cp "$work/p/data/data/com.termux/files/usr/bin/proot" termux/out/proot
cp "$work/p/data/data/com.termux/files/usr/libexec/proot/loader" termux/out/loader
cp -L "$work/t/data/data/com.termux/files/usr/lib/libtalloc.so.2" termux/out/libtalloc.so.2
cp -L "$work/s/data/data/com.termux/files/usr/lib/libandroid-shmem.so" termux/out/libandroid-shmem.so
chmod 755 termux/out/proot termux/out/loader

mkdir "$work/root"
tar -xzf base.tgz -C "$work/root"

arch=$(uname -m)
if [[ "$arch" == "aarch64" ]] || command -v qemu-aarch64-static >/dev/null 2>&1; then
    echo "NOTE: For rootfs packages, install on-device or via QEMU with mirrors.aliyun.com." >&2
fi
tar czf alpine.tgz -C "$work/root" .
echo "Prepared Termux Android-patched proot + Alpine 3.22.8 base:"
ls -lh termux/out alpine.tgz
