export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-/opt/android-ndk/android-ndk-r27b}"
export ANDROID_HOME="${ANDROID_HOME:-$PWD/.tools/sdk}"
if [[ -d "$ANDROID_HOME/ndk/27.1.12297006" && ! -d "$ANDROID_NDK_HOME" ]]; then
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.1.12297006"
fi
for jdk in "$PWD"/.tools/amazon-corretto-*; do
    if [[ -x "$jdk/bin/java" ]]; then export JAVA_HOME="$jdk"; fi
done
export PATH="$PWD/.tools/gradle-8.9/bin:$ANDROID_HOME/platform-tools:$PATH"
abi=${1:-x86_64}
case "$abi" in
    x86_64) triple=x86_64-linux-android; cpu=x86_64 ;;
    arm64-v8a) triple=aarch64-linux-android; cpu=aarch64 ;;
    *) echo "Expected x86_64 or arm64-v8a" >&2; exit 2 ;;
esac
prefix="$PWD/third_party/xkbcommon/$abi"
