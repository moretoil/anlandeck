#!/usr/bin/env bash
# Linux x86_64 / WSL. Keep Unix permissions and symlinks off the Windows mount.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .tools/alpine
cd .tools/alpine
work=$(mktemp -d /tmp/mvp-alpine.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
curl -fsSL https://github.com/proot-me/proot/releases/download/v5.5.0/proot -o proot
curl -fsSL https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.8-x86_64.tar.gz -o base.tgz
sha256sum -c <<'CHECK'
db185300a9daabbce86aca7632d8c7fdc4249f6f153171954013b70c5f491ec0  proot
2d7f46af9b7e86ad64ebeba3fe9b75b62dd5b259e708afb2ab21268f627696e5  base.tgz
CHECK
install -m 755 proot "$work/proot"
mkdir "$work/root"
tar -xzf base.tgz -C "$work/root"
cp -L /etc/resolv.conf "$work/root/etc/resolv.conf"
"$work/proot" -0 -r "$work/root" -b /dev -b /proc -w /root \
    /sbin/apk add --no-cache foot font-dejavu wayland-utils
# DNS for this offline image must not refer to the WSL host.
: > "$work/root/etc/resolv.conf"
tar czf alpine.tgz -C "$work/root" .
