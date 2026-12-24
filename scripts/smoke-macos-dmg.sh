#!/usr/bin/env bash
# Mount a built macOS .dmg, verify its Nimbus.app bundle is standalone, and launch the app
# briefly to ensure it starts without dyld errors or an immediate crash.
#
# Usage: scripts/smoke-macos-dmg.sh <dmg-file-or-dir>
set -euo pipefail

target="${1:-}"
script_dir="$(cd "$(dirname "$0")" && pwd)"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

[[ -n "$target" ]] || fail "pass a .dmg file or directory containing one"
if [[ -d "$target" ]]; then
  dmgs=()
  while IFS= read -r f; do
    dmgs+=("$f")
  done < <(find "$target" -maxdepth 2 -type f -name '*.dmg')
  (( ${#dmgs[@]} == 1 )) || fail "expected exactly one .dmg under $target, found ${#dmgs[@]}"
  dmg="${dmgs[0]}"
else
  dmg="$target"
fi
[[ -f "$dmg" ]] || fail ".dmg not found: $dmg"

work="$(mktemp -d)"
mnt="$work/mnt"
mkdir -p "$mnt"
pid=""
mounted=0
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  if [[ "$mounted" -eq 1 ]]; then
    hdiutil detach "$mnt" -force >/dev/null 2>&1 || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$dmg" >/dev/null
mounted=1

[[ -d "$mnt/Nimbus.app" ]] || fail "Nimbus.app missing in $dmg"
[[ -L "$mnt/Applications" ]] || fail "/Applications symlink missing in $dmg"

bash "$script_dir/verify-macos-bundle.sh" "$mnt/Nimbus.app"

# Copy out of the read-only DMG and launch briefly to verify the executable starts cleanly.
ditto "$mnt/Nimbus.app" "$work/Nimbus.app"
exec_name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$work/Nimbus.app/Contents/Info.plist")"
bin="$work/Nimbus.app/Contents/MacOS/$exec_name"
log="$work/app.log"

"$bin" >"$log" 2>&1 &
pid=$!

sleep 3
if ! kill -0 "$pid" 2>/dev/null; then
  cat "$log" >&2 || true
  fail "Nimbus exited within 3 seconds of launch"
fi

kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true
pid=""

echo "OK: $(basename "$dmg") mounted, verified standalone, and launched cleanly"
