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
    Device shell "run-as dev.mvp ls -lh files/arch/usr/lib/libvulkan_freedreno_kgsl.so files/arch/usr/share/vulkan/icd.d/turnip_kgsl_icd.json"
} finally {
    Device shell "rm -rf $stage"
}
