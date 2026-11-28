#!/usr/bin/env bash
# Launch the app from a built .deb and require its window to appear, then stop it.
# Usage: scripts/smoke-linux-package.sh [bundle-dir]
# With no DISPLAY this restarts itself under Xvfb (apt-get install xvfb xauth x11-utils).
set -euo pipefail

dir="${1:-target/release/bundle}"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

# CI has no display. Re-run the whole check inside xvfb-run so the app and xwininfo share it.
if [[ -z "${DISPLAY:-}" && -z "${NIMBUS_SMOKE_INNER:-}" ]]; then
  command -v xvfb-run >/dev/null || fail "no DISPLAY and xvfb-run is missing (install xvfb xauth x11-utils)"
  exec xvfb-run -a -s "-screen 0 1360x860x24" env NIMBUS_SMOKE_INNER=1 "$(readlink -f "$0")" "$@"
fi
[[ -d "$dir" ]] || fail "bundle directory not found: $dir"
command -v dpkg-deb >/dev/null || fail "dpkg-deb is required"
command -v xwininfo >/dev/null || fail "xwininfo is required (install x11-utils)"

mapfile -t debs < <(find "$dir" -maxdepth 2 -type f -name '*.deb')
(( ${#debs[@]} == 1 )) || fail "expected exactly one .deb under $dir, found ${#debs[@]}"
deb="${debs[0]}"

work="$(mktemp -d)"
# Stop the app (and anything it spawned) before removing the work directory, whichever way we exit.
cleanup() {
  if [[ -n "${pid:-}" ]]; then
    pkill -P "$pid" 2>/dev/null || true
    kill "$pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
dpkg-deb -x "$deb" "$work/root"
bin="$work/root/usr/bin/nimbus-desktop"
[[ -x "$bin" ]] || fail "the deb does not contain an executable usr/bin/nimbus-desktop"
log="$work/app.log"

# Force X11 so xwininfo can see the window on a Wayland desktop too; a virtual display has no GPU, so
# keep WebKit on software paths that don't need one.
env GDK_BACKEND=x11 WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 \
  "$bin" >"$log" 2>&1 &
pid=$!

found=""
for _ in $(seq 1 40); do
  kill -0 "$pid" 2>/dev/null || break
  if xwininfo -root -tree 2>/dev/null | grep -Eq '^[[:space:]]+0x[0-9a-fA-F]+[[:space:]]+"Nimbus":'; then
    found=1
    break
  fi
  sleep 0.5
done
[[ -n "$found" ]] || {
  tail -40 "$log" >&2 || true
  fail "no Nimbus window appeared within 20 s"
}
sleep 1
kill -0 "$pid" 2>/dev/null || {
  tail -40 "$log" >&2 || true
  fail "the app exited after opening its window"
}

echo "OK: $(basename "$deb") opened a Nimbus window and stayed running"
