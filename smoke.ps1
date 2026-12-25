param([Parameter(Mandatory)][string]$Serial, [switch]$Client)
$ErrorActionPreference = "Stop"
function Device {
    & adb -s $Serial @args
    if ($LASTEXITCODE) { throw "adb failed: $args" }
}
if ((Device shell getprop ro.product.cpu.abi).Trim() -ne 'x86_64') {
    throw 'Expected x86_64'
}
Device install -r "$PSScriptRoot/app/build/outputs/apk/debug/app-debug.apk"
Device shell am start -W -n dev.mvp/.MainActivity
Device push "$PSScriptRoot/client.sh" /data/local/tmp/mvp-client.sh
Device shell "cat /data/local/tmp/mvp-client.sh | run-as dev.mvp sh -c 'cat > files/client.sh'"
Device shell "run-as dev.mvp sh -c 'id; ls -l files/run; test -S files/run/wayland-0'"
# wl_display.sync(new_id=2), little-endian. The server replies with callback.done.
Device shell 'run-as dev.mvp sh -c ''printf "\001\000\000\000\000\000\014\000\002\000\000\000" | toybox nc -U -q 1 files/run/wayland-0 | od -tx1'''
if ($Client) {
    Device shell run-as dev.mvp sh files/client.sh
}
