#!/usr/bin/env bash
# Download the libmpv Android library (mpv + FFmpeg + JNI wrapper) that the TV app plays video
# with, into apps/android-tv/app/libs, and check its SHA-256. It is
# jarnedemeulemeester/libmpv-android v1.0.0, mirrored in this repository's deps-libmpv release.
set -euo pipefail
cd "$(dirname "$0")/.."
url="https://github.com/nrpeeee/nimbus/releases/download/deps-libmpv/libmpv-release.aar"
sha256="53748961efbbdbc7e6ed9142296185256531037cd45f1df0e734997c522182fe"
dest=apps/android-tv/app/libs
aar="$dest/libmpv-release.aar"

if [[ -f "$aar" ]]; then
  got="$(sha256sum "$aar" | cut -d' ' -f1)"
  [[ "$got" == "$sha256" ]] || { echo "$aar has SHA-256 $got, expected $sha256 (delete it to download again)" >&2; exit 1; }
  echo "libmpv AAR already in $dest"
  exit 0
fi
mkdir -p "$dest"
curl -fsSL --retry 3 -o "$aar.part" "$url"
got="$(sha256sum "$aar.part" | cut -d' ' -f1)"
if [[ "$got" != "$sha256" ]]; then
  rm -f "$aar.part"
  echo "downloaded AAR has SHA-256 $got, expected $sha256" >&2
  exit 1
fi
mv "$aar.part" "$aar"
echo "libmpv AAR -> $aar"
