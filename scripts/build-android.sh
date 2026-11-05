#!/usr/bin/env bash
# Build the Rust core for Android, refresh the Kotlin bindings and assemble the APK.
# Needs: ANDROID_HOME (SDK), ANDROID_NDK_HOME (NDK r28), cargo-ndk, JDK 17+.
set -euo pipefail
cd "$(dirname "$0")/.."

node scripts/version.mjs bump
scripts/fetch-libmpv-android.sh

cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 24 \
  -o apps/android-tv/app/src/main/jniLibs build --release -p nimbus-ffi

cargo build -p nimbus-ffi
cargo run -q -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
  --library target/debug/libnimbus_ffi.so --language kotlin --no-format \
  --out-dir apps/android-tv/app/src/main/java

cd apps/android-tv
./gradlew assembleRelease
echo "APK: apps/android-tv/app/build/outputs/apk/release/app-release.apk"
