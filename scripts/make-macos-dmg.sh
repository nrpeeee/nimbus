#!/usr/bin/env bash
# Package a standalone Nimbus.app into Nimbus-<version>-aarch64.dmg.
#
# Usage: scripts/make-macos-dmg.sh <path/to/Nimbus.app> <output-dir>
set -euo pipefail

app="${1:-}"
out_dir="${2:-}"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

[[ -n "$app" && -d "$app" ]] || fail "app bundle not found: $app"
[[ -n "$out_dir" ]] || fail "output directory is required"

plist="$app/Contents/Info.plist"
[[ -f "$plist" ]] || fail "Info.plist missing: $plist"
version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")"
[[ -n "$version" ]] || fail "CFBundleShortVersionString is empty"

mkdir -p "$out_dir"
dmg="$out_dir/Nimbus-${version}-aarch64.dmg"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

ditto "$app" "$stage/Nimbus.app"
ln -s /Applications "$stage/Applications"

rm -f "$dmg"
hdiutil create \
  -volname "Nimbus" \
  -srcfolder "$stage" \
  -ov \
  -format UDZO \
  "$dmg"

[[ -f "$dmg" ]] || fail "failed to create $dmg"
echo "$dmg"
