#!/usr/bin/env bash
# Prepare Arch Linux ARM (aarch64, glibc) + glibc KGSL Turnip ICD.
# Converts hardlinks to symlinks and strips /dev nodes so Android SELinux / toybox tar extracts cleanly.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .tools/arch-arm64/turnip-glibc
cd .tools/arch-arm64

ARCH_URL="https://mirrors.tuna.tsinghua.edu.cn/archlinuxarm/os/ArchLinuxARM-aarch64-latest.tar.gz"
TURNIP_URL="https://github.com/The412Banner/Banners-Turnip/releases/download/v27.0.0-20261225-r2/Turnip-v27.0.0-20261225-r2-Linux.zip"

if [[ ! -f arch.tgz ]]; then
    curl -fSL "$ARCH_URL" -o arch.tgz
fi
if [[ ! -f turnip-glibc/turnip-linux.zip ]]; then
    curl -fSL "$TURNIP_URL" -o turnip-glibc/turnip-linux.zip
fi
unzip -oq turnip-glibc/turnip-linux.zip -d turnip-glibc

if [[ ! -f arch-android.tgz ]]; then
    python3 - <<'PY'
import os, tarfile
src = "arch.tgz"
dst = "arch-android.tgz"
n_hl = 0
with tarfile.open(src, "r:gz") as tin, tarfile.open(dst, "w:gz", compresslevel=1) as tout:
    for m in tin:
        if m.name.startswith("./dev/") or m.name == "./dev":
            continue
        if m.ischr() or m.isblk() or m.isfifo():
            continue
        if m.islnk():
            n_hl += 1
            m.type = tarfile.SYMTYPE
            m.linkname = os.path.relpath(m.linkname, os.path.dirname(m.name))
            tout.addfile(m)
        elif m.isfile():
            tout.addfile(m, tin.extractfile(m))
        else:
            if m.isdir():
                m.mode |= 0o200
            tout.addfile(m)
print(f"Converted {n_hl} hardlinks -> symlinks: {dst} ({os.path.getsize(dst)//(1024*1024)} MB)")
PY
fi

echo "Prepared Arch Linux ARM (Android-ready) + glibc KGSL Turnip:"
ls -lh arch-android.tgz turnip-glibc/
