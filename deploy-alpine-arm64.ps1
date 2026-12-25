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
$stage = "/data/local/tmp/mvp-arm64-$([guid]::NewGuid().ToString('N'))"
Device shell mkdir -p $stage
try {
    $tp = "$PSScriptRoot/.tools/alpine-arm64/termux/out"
    foreach ($f in 'proot', 'loader', 'libtalloc.so.2', 'libandroid-shmem.so') {
        if (!(Test-Path "$tp/$f")) {
            throw "Missing $tp/$f. Run 'bash prepare-alpine-arm64.sh' in WSL first."
        }
    }
    Device push "$PSScriptRoot/client.sh" "$stage/client.sh"
    Device push "$PSScriptRoot/shm-test-arm64" "$stage/shm-test"
    Device push "$PSScriptRoot/pcm-test-arm64" "$stage/pcm-test"
    Device push "$tp/proot" "$stage/proot"
    Device push "$tp/loader" "$stage/loader"
    Device push "$tp/libtalloc.so.2" "$stage/libtalloc.so.2"
    Device push "$tp/libandroid-shmem.so" "$stage/libandroid-shmem.so"

    Device shell "run-as dev.mvp sh -c 'killall proot foot 2>/dev/null || true; sleep 0.2; mkdir -p files/bin files/tmp && chmod 700 files/bin files/tmp'"
    Device shell "run-as dev.mvp sh -c 'cd files && rm -f bin/proot bin/loader && cp $stage/proot bin/proot && cp $stage/loader bin/loader && cp $stage/libtalloc.so.2 bin/libtalloc.so.2 && cp $stage/libandroid-shmem.so bin/libandroid-shmem.so && chmod 700 bin/proot bin/loader && chmod 644 bin/*.so*'"
    Device shell "cat $stage/client.sh | run-as dev.mvp sh -c 'cat > files/client.sh && chmod 700 files/client.sh'"
    Device shell "cat $stage/shm-test | run-as dev.mvp sh -c 'cat > files/shm-test && chmod 700 files/shm-test'"
    Device shell "cat $stage/pcm-test | run-as dev.mvp sh -c 'cat > files/pcm-test && chmod 700 files/pcm-test'"
    Device shell am start -W -n dev.mvp/.MainActivity

    if ((Device shell "run-as dev.mvp sh -c 'if test -d files/rootfs; then echo installed; else echo new; fi'").Trim() -eq 'new') {
        $alpine = "$PSScriptRoot/.tools/alpine-arm64/alpine.tgz"
        if (!(Test-Path $alpine)) {
            throw "Missing $alpine. Run 'bash prepare-alpine-arm64.sh' in WSL first."
        }
        Device push $alpine "$stage/alpine.tgz"
        Device shell "run-as dev.mvp sh -c 'cd files && mkdir -p tmp/image && tar -xzf $stage/alpine.tgz -C tmp/image && mv tmp/image rootfs'"
    }
    Device shell "run-as dev.mvp ls -lh files/bin files/shm-test files/pcm-test"
} finally {
    Device shell "rm -rf $stage"
}
