#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
url="https://github.com/nrpeeee/nimbus/releases/download/deps-libmpv/libmpv-release.aar"
sha256="53748961efbbdbc7e6ed9142296185256531037cd45f1df0e734997c522182fe"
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