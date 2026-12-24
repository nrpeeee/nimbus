#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
url="https://repo1.maven.org/maven2/dev/jdtech/mpv/libmpv/1.0.0/libmpv-1.0.0.aar"
sha256="df146592480fc8418415a06b1f1a1d6318b0088e21f52254b0e9a82b61ca8fa2"
dest=apps/android-tv/app/libs
aar="$dest/libmpv-release.aar"

hash_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

if [[ -f "$aar" ]]; then
  got="$(hash_file "$aar")"
  [[ "$got" == "$sha256" ]] || { echo "$aar has SHA-256 $got, expected $sha256 (delete it to download again)" >&2; exit 1; }
  echo "libmpv AAR already in $dest"
  exit 0
fi

mkdir -p "$dest"
trap 'rm -f "$aar.part"' EXIT
curl -fsSL --retry 3 -o "$aar.part" "$url"
got="$(hash_file "$aar.part")"
if [[ "$got" != "$sha256" ]]; then
  echo "downloaded AAR has SHA-256 $got, expected $sha256" >&2
  exit 1
fi
mv "$aar.part" "$aar"
trap - EXIT
echo "libmpv AAR -> $aar"