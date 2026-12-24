#!/usr/bin/env bash
# Install a built Flatpak for this user and check it: version, license texts, playback with its own libmpv, app window.
# Usage: scripts/smoke-flatpak.sh [path/to/nimbus.flatpak]   (default: target/flatpak/nimbus.flatpak)
# Needs flatpak and xvfb-run. Leaves the Flatpak installed; the app runs with a throwaway data folder.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bundle="${1:-$root/target/flatpak/nimbus.flatpak}"
app=dev.nimbus.media
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
[[ -f "$bundle" ]] || fail "not found: $bundle"
for tool in flatpak xvfb-run python3; do
  command -v "$tool" >/dev/null || fail "$tool is not installed"
done

flatpak install --user --noninteractive --reinstall "$bundle"

want="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$root/version.json")"
got="$(flatpak info --user "$app" | sed -n 's/^ *Version: *//p')"
[[ "$got" == "$want" ]] || fail "the Flatpak says version '$got', version.json says '$want' (packaging/flatpak/$app.metainfo.xml)"
echo "OK: version $got"

for file in LICENSE THIRD_PARTY_NOTICES.md; do
  flatpak run --command=test "$app" -s "/app/share/licenses/$app/$file" || fail "missing license text: $file"
done
echo "OK: license texts"

timeout 60 flatpak run --command=python3 --filesystem="$root/scripts:ro" --filesystem="$root/tests/fixtures/media:ro" \
  "$app" "$root/scripts/smoke-flatpak.py" "$root/tests/fixtures/media/sample.mp4" || fail "its libmpv didn't play the test video"

# The app itself, on a virtual display without a GPU. It logs this line once libmpv draws into its window.
work="$(mktemp -d)"
cleanup() {
  flatpak kill "$app" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
log="$work/app.log"
env -u WAYLAND_DISPLAY GDK_BACKEND=x11 xvfb-run -a -s "-screen 0 1360x860x24" \
  flatpak run --nosocket=wayland --socket=x11 --env=XDG_DATA_HOME=/tmp/nimbus-smoke --env=LIBGL_ALWAYS_SOFTWARE=1 \
  "$app" >"$log" 2>&1 &
pid=$!
ready=""
for _ in $(seq 1 60); do
  kill -0 "$pid" 2>/dev/null || break
  if grep -q "in-window video: OpenGL ready" "$log"; then ready=1; break; fi
  sleep 0.5
done
[[ -n "$ready" ]] || { tail -40 "$log" >&2; fail "the app didn't get its window and video ready within 30 s"; }
sleep 2
kill -0 "$pid" 2>/dev/null || { tail -40 "$log" >&2; fail "the app exited after opening its window"; }
echo "OK: $(basename "$bundle") opened its window and stayed running"
