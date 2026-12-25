#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source env.sh
mkdir -p .tools
archive=.tools/x.tar.xz
if [[ ! -f $archive ]]; then
    curl -fLSs https://xkbcommon.org/download/libxkbcommon-1.7.0.tar.xz -o "$archive"
fi
echo "65782f0a10a4b455af9c6baab7040e2f537520caa2ec2092805cdfd36863b247  $archive" | sha256sum -c -
tar xf "$archive" -C .tools
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
cross=".tools/$abi.ini"
cat > "$cross" <<EOF
[binaries]
c = '$bin/${triple}28-clang'
ar = '$bin/llvm-ar'
strip = '$bin/llvm-strip'
[host_machine]
system = 'android'
cpu_family = '$cpu'
cpu = '$cpu'
endian = 'little'
[properties]
needs_exe_wrapper = true
EOF
out=".tools/xkb-$abi"
meson setup "$out" .tools/libxkbcommon-1.7.0 --cross-file "$cross" \
    --prefix "$prefix" --libdir lib --buildtype release -Db_staticpic=true \
    -Ddefault_library=static -Denable-wayland=false -Denable-x11=false \
    -Denable-docs=false -Denable-tools=false -Denable-xkbregistry=false \
    -Denable-bash-completion=false
ninja -C "$out" libxkbcommon.a
meson install -C "$out" --no-rebuild
test -s "$prefix/lib/libxkbcommon.a"
test -s "$prefix/include/xkbcommon/xkbcommon.h"
