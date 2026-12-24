#!/usr/bin/env bash
# Check a release APK before handing it out:
#   scripts/verify-apk.sh apps/android-tv/app/build/outputs/apk/release/app-release.apk
# Needs ANDROID_HOME (build-tools). Fails on any problem (set ALLOW_DEBUG_KEY=1 to permit debug signing).
set -euo pipefail
APK=${1:?usage: verify-apk.sh app-release.apk}
[[ -f "$APK" ]] || { echo "!! APK not found: $APK" >&2; exit 1; }

BT=$(ls -1d "${ANDROID_HOME:?set ANDROID_HOME}"/build-tools/* 2>/dev/null | awk -F/ '{print $NF "\t" $0}' | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1 | cut -f2-)
[[ -n "$BT" && -d "$BT" ]] || { echo "!! no build-tools found under $ANDROID_HOME/build-tools" >&2; exit 1; }

echo "== signature"
APKSIGNER="$BT/apksigner"
[[ -f "$APKSIGNER" ]] || APKSIGNER="$BT/apksigner.bat" # Git Bash on Windows
CERTS=$("$APKSIGNER" verify --verbose --print-certs "$APK")
# Everything but the per-file warnings: how the signer lines start depends on the build-tools version.
echo "$CERTS" | grep -v "^WARNING"
if echo "$CERTS" | grep -q "CN=Android Debug"; then
  if [[ "${ALLOW_DEBUG_KEY:-0}" == "1" ]]; then
    echo "!! signed with the DEBUG key (allowed via ALLOW_DEBUG_KEY=1)"
  else
    echo "!! signed with the DEBUG key: fine for your own devices, not for distribution" >&2
    exit 1
  fi
fi

echo "== alignment (16 KB pages, required for Android 15+ devices)"
"$BT/zipalign" -c -P 16 4 "$APK" && echo ok

echo "== manifest"
BADGING=$("$BT/aapt2" dump badging "$APK")
echo "$BADGING" | grep -E "^package:|leanback-launchable|native-code"
if echo "$BADGING" | grep -Eq "^application-debuggable\b"; then echo "!! debuggable build" >&2; exit 1; fi

echo "== native libraries"
LIBS=$(unzip -Z1 "$APK" | grep -E '^lib/.*\.so$' | sort)
echo "$LIBS"
for abi in arm64-v8a armeabi-v7a; do
  for lib in libnimbus_ffi.so libmpv.so libplayer.so; do
    grep -qx "lib/$abi/$lib" <<<"$LIBS" || { echo "!! missing lib/$abi/$lib" >&2; exit 1; }
  done
done
if grep -Eq '^lib/x86_64/' <<<"$LIBS"; then echo "!! x86_64 libraries in a release APK (debug-only)" >&2; exit 1; fi
echo "== license texts"
unzip -Z1 "$APK" | grep -x 'assets/licenses/LICENSE.txt' || { echo "!! missing assets/licenses/LICENSE.txt" >&2; exit 1; }
echo "APK looks good."