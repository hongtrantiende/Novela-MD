#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export JAVA_HOME="${JAVA_HOME:-$ROOT/../toolchains/jdk}"
export ANDROID_HOME="${ANDROID_HOME:-$ROOT/../toolchains/android-sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export PATH="$HOME/.cargo/bin:$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  ANDROID_NDK_HOME="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -1)"
  export ANDROID_NDK_HOME
fi
export LIBCLANG_PATH="${LIBCLANG_PATH:-/usr/lib/llvm-18/lib}"
cd "$ROOT"
rustup target add aarch64-linux-android >/dev/null
if ! command -v cargo-ndk >/dev/null; then cargo install cargo-ndk --locked; fi
cargo ndk --target arm64-v8a --platform 26 -- build --release -p novela-android
mkdir -p android/app/src/main/jniLibs/arm64-v8a
cp target/aarch64-linux-android/release/libnovela_android.so android/app/src/main/jniLibs/arm64-v8a/
# UniFFI bindgen dlopens the library, so generate from a host build.
cargo build -q -p novela-android
cargo run -q -p novela-android --bin uniffi-bindgen -- generate \
  --library target/debug/libnovela_android.so --language kotlin --no-format \
  --out-dir android/app/src/main/java
cd android
if [ -x ./gradlew ]; then ./gradlew --no-daemon assembleDebug; else gradle --no-daemon assembleDebug; fi
ls -lh app/build/outputs/apk/debug/*.apk app/src/main/jniLibs/arm64-v8a/libnovela_android.so
