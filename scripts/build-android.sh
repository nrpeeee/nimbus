#!/usr/bin/env bash
# Build the Rust core for Android, refresh the Kotlin bindings and assemble the APK.
# Needs: ANDROID_HOME (SDK), ANDROID_NDK_HOME (NDK r28), cargo-ndk, JDK 17+.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${ANDROID_HOME:?Set ANDROID_HOME to your Android SDK path}"
if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  ndk_dir="$(ls -1d "$ANDROID_HOME/ndk/"* 2>/dev/null | sort -V | tail -n 1 || true)"
  [[ -n "$ndk_dir" ]] || { echo "No NDK found under $ANDROID_HOME/ndk" >&2; exit 1; }
  export ANDROID_NDK_HOME="$ndk_dir"
fi

case "$(uname -s)" in
  Darwin) host_lib="target/debug/libnimbus_ffi.dylib" ;;
  *)      host_lib="target/debug/libnimbus_ffi.so" ;;
esac

node scripts/version.mjs bump
scripts/fetch-libmpv-android.sh

cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 24 \
  -o apps/android-tv/app/src/main/jniLibs build --release -p nimbus-ffi

cargo build -p nimbus-ffi
cargo run -q -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
  --library "$host_lib" --language kotlin --no-format \
  --out-dir apps/android-tv/app/src/main/java

cd apps/android-tv
./gradlew assembleRelease
echo "APK: apps/android-tv/app/build/outputs/apk/release/app-release.apk"