#!/usr/bin/env bash
# Download the libmpv Android library (mpv + FFmpeg + JNI wrapper) that the TV
# app plays video with, into apps/android-tv/app/libs. Needs the GitHub CLI (gh).
set -euo pipefail
cd "$(dirname "$0")/.."
dest=apps/android-tv/app/libs
if compgen -G "$dest/*.aar" >/dev/null; then
  echo "libmpv AAR already in $dest"
  exit 0
fi
mkdir -p "$dest"
gh release download v1.0.0 --repo jarnedemeulemeester/libmpv-android --pattern '*.aar' --dir "$dest"
ls -la "$dest"
