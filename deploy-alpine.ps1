param([string]$Serial = '127.0.0.1:16384')
$ErrorActionPreference = 'Stop'
function Device {
    & adb -s $Serial @args
    if ($LASTEXITCODE) { throw "adb failed: $args" }
}
if ((Device shell getprop ro.product.cpu.abi).Trim() -ne 'x86_64') {
    throw 'Expected x86_64'
}
$stage = "/data/local/tmp/mvp-$([guid]::NewGuid().ToString('N'))"
Device shell mkdir $stage
try {
    Device push "$PSScriptRoot/client.sh" "$stage/client.sh"
    Device shell "cat $stage/client.sh | run-as dev.mvp sh -c 'mkdir -p files && cat > files/client.sh'"
    Device shell am start -W -n dev.mvp/.MainActivity
    Device shell "run-as dev.mvp sh -c 'cd files && mkdir -p tmp bin && chmod 700 tmp bin'"
    if ((Device shell "run-as dev.mvp sh -c 'if test -d files/rootfs; then echo installed; else echo new; fi'").Trim() -eq 'new') {
        Device push "$PSScriptRoot/.tools/alpine/proot" "$stage/proot"
        Device push "$PSScriptRoot/.tools/alpine/alpine.tgz" "$stage/alpine.tgz"
        Device shell "run-as dev.mvp sh -c 'cd files && cp $stage/proot bin/proot && chmod 700 bin/proot && mkdir tmp/image && tar -xzf $stage/alpine.tgz -C tmp/image && mv tmp/image rootfs'"
    }
    Device shell run-as dev.mvp env PROOT_VERBOSE=1 sh files/client.sh wayland-info
} finally {
    Device shell "rm -f $stage/client.sh $stage/proot $stage/alpine.tgz; rmdir $stage"
}
