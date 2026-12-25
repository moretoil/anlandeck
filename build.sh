#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source env.sh
rustup target add "$triple"
test -s "$prefix/lib/libxkbcommon.a" || bash build-xkbcommon.sh "$abi"
export RUSTFLAGS="-L native=$prefix/lib"
cargo ndk -t "$abi" --platform 28 -o app/src/main/jniLibs build --release
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$HOME/.gradle-mvp}"
gradle --project-cache-dir "$GRADLE_USER_HOME/project" -Pabi="$abi" :app:assembleDebug
