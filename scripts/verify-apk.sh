#!/usr/bin/env bash
# Check a release APK before handing it out:
#   scripts/verify-apk.sh apps/android-tv/app/build/outputs/apk/release/app-release.apk
# Needs ANDROID_HOME (build-tools). Fails on any problem.
set -euo pipefail
APK=${1:?usage: verify-apk.sh app-release.apk}
BT=$(ls -d "${ANDROID_HOME:?set ANDROID_HOME}"/build-tools/* | sort -V | tail -1)
echo "== signature"
"$BT/apksigner" verify --verbose --print-certs "$APK" | grep -E "Verified using|Signer #1 certificate (DN|SHA-256)"
if "$BT/apksigner" verify --print-certs "$APK" | grep -q "CN=Android Debug"; then
  echo "!! signed with the DEBUG key: fine for your own devices, not for distribution"
fi
echo "== alignment (16 KB pages, required for Android 15+ devices)"
"$BT/zipalign" -c -P 16 4 "$APK" && echo ok
echo "== manifest"
BADGING=$("$BT/aapt2" dump badging "$APK")
echo "$BADGING" | grep -E "^package:|leanback-launchable|native-code"
if echo "$BADGING" | grep -q "application-debuggable"; then echo "!! debuggable build"; exit 1; fi
echo "== native libraries"
LIBS=$(unzip -l "$APK" | awk '/lib\/.*\.so$/ {print $4}' | sort)
echo "$LIBS"
for abi in arm64-v8a armeabi-v7a; do
  for lib in libnimbus_ffi.so libmpv.so libplayer.so; do
    [[ "$LIBS" == *"lib/$abi/$lib"* ]] || { echo "!! missing lib/$abi/$lib"; exit 1; }
  done
done
if [[ "$LIBS" == *"lib/x86_64/"* ]]; then echo "!! x86_64 libraries in a release APK (debug-only)"; exit 1; fi
echo "APK looks good."
