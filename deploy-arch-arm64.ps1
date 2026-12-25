param([Parameter(Mandatory = $true)][string]$Serial)
$ErrorActionPreference = 'Stop'
function Device {
    & adb -s $Serial @args
    if ($LASTEXITCODE) { throw "adb failed: $args" }
}
$abi = (Device shell getprop ro.product.cpu.abi).Trim()
if ($abi -ne 'arm64-v8a') {
    throw "Expected arm64-v8a device, got: $abi"
}
$archTar = "$PSScriptRoot/.tools/arch-arm64/arch-android.tgz"
if (!(Test-Path $archTar)) { throw "Missing $archTar. Run 'bash prepare-arch-arm64.sh' in WSL first." }
$turnipDir = "$PSScriptRoot/.tools/arch-arm64/turnip-glibc"
$turnipSo = Get-ChildItem "$turnipDir/*.so" | Select-Object -First 1
if (!$turnipSo) { throw "Missing glibc Turnip .so in $turnipDir" }

$stage = "/data/local/tmp/mvp-arch-$([guid]::NewGuid().ToString('N'))"
Device shell mkdir -p $stage
try {
    Device push "$PSScriptRoot/client.sh" "$stage/client.sh"
    Device shell "cat $stage/client.sh | run-as dev.mvp sh -c 'cat > files/client.sh && chmod 700 files/client.sh'"

    if ((Device shell "run-as dev.mvp sh -c 'if test -d files/arch/usr; then echo installed; else echo new; fi'").Trim() -eq 'new') {
        Device push $archTar "$stage/arch-android.tgz"
        Device shell "run-as dev.mvp sh -c 'cd files && chmod -R u+w arch 2>/dev/null || true; rm -rf arch && mkdir -p arch && tar -xzf $stage/arch-android.tgz -C arch 2>/dev/null || true'"
    }

    # Install glibc KGSL Turnip ICD inside files/arch/
    Device push $turnipSo.FullName "$stage/libvulkan_freedreno_kgsl.so"
    $tmpIcd = "$PSScriptRoot/.tools/arch-arm64/turnip_kgsl_icd.json"
    [System.IO.File]::WriteAllText(
        $tmpIcd,
        '{"file_format_version":"1.0.0","ICD":{"library_path":"/usr/lib/libvulkan_freedreno_kgsl.so","api_version":"1.3.0"}}',
        (New-Object System.Text.UTF8Encoding($false))
    )
    Device push $tmpIcd "$stage/turnip_kgsl_icd.json"
    Device shell "run-as dev.mvp sh -c 'chmod u+w files/arch/etc/ca-certificates/extracted/cadir 2>/dev/null || true; rm -f files/arch/etc/resolv.conf && echo nameserver 223.5.5.5 > files/arch/etc/resolv.conf && echo nameserver 114.114.114.114 >> files/arch/etc/resolv.conf'"
    Device shell "run-as dev.mvp sh -c 'mkdir -p files/arch/usr/lib files/arch/usr/share/vulkan/icd.d && cp $stage/libvulkan_freedreno_kgsl.so files/arch/usr/lib/libvulkan_freedreno_kgsl.so && chmod 755 files/arch/usr/lib/libvulkan_freedreno_kgsl.so && cp $stage/turnip_kgsl_icd.json files/arch/usr/share/vulkan/icd.d/turnip_kgsl_icd.json'"

    # Configure USTC/Aliyun mirrors + PRoot-safe pacman 7 options (DisableSandbox, no DownloadUser)
    $setupSh = @'
#!/usr/bin/bash
set -euo pipefail
echo 'Server = https://mirrors.ustc.edu.cn/archlinuxarm/$arch/$repo' > /etc/pacman.d/mirrorlist
echo 'Server = https://mirrors.aliyun.com/archlinuxarm/$arch/$repo' >> /etc/pacman.d/mirrorlist
sed -i 's/^SigLevel.*/SigLevel = Never/' /etc/pacman.conf
sed -i 's/^CheckSpace/#CheckSpace/' /etc/pacman.conf
sed -i 's/^DownloadUser.*/#DownloadUser/' /etc/pacman.conf
grep -q '^DisableSandbox' /etc/pacman.conf || sed -i '/^\[options\]/a DisableSandbox' /etc/pacman.conf
'@
    $tmpSetup = "$PSScriptRoot/.tools/arch-arm64/configure-pacman.sh"
    [System.IO.File]::WriteAllText($tmpSetup, ($setupSh -replace "`r`n", "`n"), (New-Object System.Text.UTF8Encoding($false)))
    Device push $tmpSetup "$stage/configure-pacman.sh"
    Device shell "cat $stage/configure-pacman.sh | run-as dev.mvp sh -c 'cat > files/arch/tmp/configure-pacman.sh && chmod 700 files/arch/tmp/configure-pacman.sh'; run-as dev.mvp sh files/client.sh arch /usr/bin/bash /tmp/configure-pacman.sh"

    # Deploy isolated ANGLE (Vulkan + Wayland WSI) and compile vkwrap libvulkan.so.1 if tarball/compiler available
    $angleTar = "$PSScriptRoot/.tools/angle-ci/angle-arm64-wayland-vulkan.tar.gz"
    if (Test-Path $angleTar) {
        Device push $angleTar "$stage/angle-arm64-wayland-vulkan.tar.gz"
        Device shell "run-as dev.mvp sh -c 'mkdir -p files/arch/opt/angle && tar -xzf $stage/angle-arm64-wayland-vulkan.tar.gz -C files/arch/opt/angle && ln -sf libEGL.so files/arch/opt/angle/libEGL.so.1 && ln -sf libGLESv2.so files/arch/opt/angle/libGLESv2.so.2'"
    } else {
        Write-Warning "Skipping ANGLE tarball extract: $angleTar not found."
    }

    $vkwrapSrc = "$PSScriptRoot/vkwrap.c"
    if (Test-Path $vkwrapSrc) {
        Device push $vkwrapSrc "$stage/vkwrap.c"
        Device shell "cat $stage/vkwrap.c | run-as dev.mvp sh -c 'mkdir -p files/arch/opt/angle files/arch/tmp && cat > files/arch/tmp/vkwrap.c'"
        $compileSh = @'
#!/usr/bin/bash
set -euo pipefail
CC=/usr/bin/aarch64-unknown-linux-gnu-gcc
if [ ! -x "$CC" ]; then
    CC="$(command -v gcc || true)"
fi
if [ -z "$CC" ] || [ ! -f /usr/include/vulkan/vulkan.h ]; then
    echo "WARN: gcc or vulkan-headers missing; install them in Arch and re-run to build /opt/angle/libvulkan.so.1"
    exit 0
fi
"$CC" -shared -fPIC -O2 -Wl,-soname,libvulkan.so.1 /tmp/vkwrap.c -ldl -o /opt/angle/libvulkan.so.1
rm -f /tmp/vkwrap.c
'@
        $tmpCompile = "$PSScriptRoot/.tools/arch-arm64/build-vkwrap.sh"
        [System.IO.File]::WriteAllText($tmpCompile, ($compileSh -replace "`r`n", "`n"), (New-Object System.Text.UTF8Encoding($false)))
        Device push $tmpCompile "$stage/build-vkwrap.sh"
        Device shell "cat $stage/build-vkwrap.sh | run-as dev.mvp sh -c 'cat > files/arch/tmp/build-vkwrap.sh && chmod 700 files/arch/tmp/build-vkwrap.sh'; run-as dev.mvp sh files/client.sh arch /usr/bin/bash /tmp/build-vkwrap.sh"
    }

    # Deploy niri-tablet binary + config + libdisplay-info.so.1 compatibility symlink
    $niriTar = "$PSScriptRoot/.tools/niri-tablet-ci/niri-tablet-arm64.tar.gz"
    if (Test-Path $niriTar) {
        Device push $niriTar "$stage/niri-tablet-arm64.tar.gz"
        Device shell "run-as dev.mvp sh -c 'mkdir -p files/arch/opt/niri-tablet && tar -xzf $stage/niri-tablet-arm64.tar.gz -C files/arch/opt/niri-tablet && chmod 755 files/arch/opt/niri-tablet/niri'"
    } else {
        Write-Warning "Skipping niri-tablet extract: $niriTar not found."
    }

    $niriCfg = "$PSScriptRoot/niri-config.kdl"
    if (Test-Path $niriCfg) {
        Device push $niriCfg "$stage/niri-config.kdl"
        Device shell "cat $stage/niri-config.kdl | run-as dev.mvp sh -c 'mkdir -p files/arch/root/.config/niri && cat > files/arch/root/.config/niri/config.kdl'"
    }

    Device shell "run-as dev.mvp sh -c 'if test -e files/arch/usr/lib/libdisplay-info.so.4; then ln -sf libdisplay-info.so.4 files/arch/usr/lib/libdisplay-info.so.1; fi'"

    Device shell "run-as dev.mvp ls -lh files/arch/usr/lib/libvulkan_freedreno_kgsl.so files/arch/usr/share/vulkan/icd.d/turnip_kgsl_icd.json files/arch/opt/angle/libvulkan.so.1 files/arch/opt/niri-tablet/niri files/arch/root/.config/niri/config.kdl 2>/dev/null || true"
} finally {
    Device shell "rm -rf $stage"
}
