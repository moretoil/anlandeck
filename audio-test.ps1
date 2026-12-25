param([string]$Serial = '127.0.0.1:16384', [ValidateRange(1,10)][int]$Seconds = 1)
$ErrorActionPreference = 'Stop'
function Device {
    & adb -s $Serial @args
    if ($LASTEXITCODE) { throw "adb failed: $args" }
}
$stage = "/data/local/tmp/mvp-pcm-$([guid]::NewGuid().ToString('N'))"
try {
    Device push "$PSScriptRoot/.tools/pcm-test" $stage
    Device shell "cat $stage | run-as dev.mvp sh -c 'cat > files/rootfs/usr/local/bin/pcm-test && chmod 700 files/rootfs/usr/local/bin/pcm-test'"
    Device shell run-as dev.mvp sh files/client.sh /usr/local/bin/pcm-test $Seconds
    Device shell 'logcat -d --pid=$(pidof dev.mvp) | grep MvpAudio | tail -6'
} finally {
    Device shell rm -f $stage
}
