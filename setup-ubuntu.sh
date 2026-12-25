#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")"
sudo apt-get update
sudo apt-get install -y build-essential curl ca-certificates unzip xz-utils bison flex meson ninja-build pkg-config openjdk-17-jdk-headless
if ! command -v rustup >/dev/null; then
    curl -fsSL https://sh.rustup.rs -o /tmp/mvp-rustup.sh
    sh /tmp/mvp-rustup.sh -y --profile minimal
    source "$HOME/.cargo/env"
fi
cargo install cargo-ndk --version 4.1.2 --locked
mkdir -p .tools
curl -fLsS https://services.gradle.org/distributions/gradle-8.9-bin.zip -o .tools/g.zip
unzip -qo .tools/g.zip -d .tools
curl -fLsS https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip -o .tools/sdk.zip
unzip -qo .tools/sdk.zip -d .tools
export ANDROID_HOME="$PWD/.tools/sdk"
mkdir -p "$ANDROID_HOME"
yes | .tools/cmdline-tools/bin/sdkmanager --sdk_root="$ANDROID_HOME" \
    "platforms;android-35" "platform-tools" "build-tools;34.0.0" "ndk;27.1.12297006"
