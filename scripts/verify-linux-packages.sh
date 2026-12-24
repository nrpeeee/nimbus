#!/usr/bin/env bash
# Check the Linux bundles Tauri produced: dependency metadata and payload.
# Usage: scripts/verify-linux-packages.sh [bundle-dir]
# Runs after `pnpm tauri build --bundles deb,rpm`; needs dpkg-deb and rpm.
set -euo pipefail

dir="${1:-target/release/bundle}"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

[[ -d "$dir" ]] || fail "bundle directory not found: $dir"

mapfile -t debs < <(find "$dir" -maxdepth 2 -type f -name '*.deb')
mapfile -t rpms < <(find "$dir" -maxdepth 2 -type f -name '*.rpm')
(( ${#debs[@]} == 1 )) || fail "expected exactly one .deb under $dir, found ${#debs[@]}"
(( ${#rpms[@]} == 1 )) || fail "expected exactly one .rpm under $dir, found ${#rpms[@]}"
deb="${debs[0]}"
rpm="${rpms[0]}"

command -v dpkg-deb >/dev/null || fail "dpkg-deb is required"
command -v rpm >/dev/null || fail "rpm is required (on Ubuntu: apt-get install rpm)"

echo "checking $(basename "$deb")"
[[ "$(dpkg-deb -f "$deb" Package)" == "nimbus" ]] || fail "deb package name is not nimbus"
depends="$(dpkg-deb -f "$deb" Depends)"
for want in 'libmpv2' 'libwebkit2gtk-4.1-0' 'libgtk-3-0'; do
  grep -Fq -- "$want" <<<"$depends" || fail "deb Depends is missing '$want': $depends"
done
# libmpv1 (mpv 0.34, client API 1.x) would satisfy apt but Nimbus refuses it at runtime (it needs API 2.x).
! grep -Fq 'libmpv1' <<<"$depends" || fail "deb Depends allows libmpv1, which Nimbus can't use: $depends"
contents="$(dpkg-deb -c "$deb")"
grep -q 'usr/bin/nimbus-desktop' <<<"$contents" || fail "deb does not install usr/bin/nimbus-desktop"
grep -Eq 'usr/share/applications/[^/]+\.desktop' <<<"$contents" || fail "deb does not install a .desktop file"
grep -Eq 'usr/share/icons/hicolor/.+/apps/.+\.png' <<<"$contents" || fail "deb does not install an icon"
grep -q '/LICENSE\.txt' <<<"$contents" || fail "deb does not install the license text"

echo "checking $(basename "$rpm")"
rpmdb="$(mktemp -d)"
trap 'rm -rf "$rpmdb"' EXIT
requires="$(rpm -qp --nosignature --dbpath "$rpmdb" --requires "$rpm" 2>/dev/null)" || fail "rpm could not read $rpm"
for want in 'libmpv.so.2' 'libwebkit2gtk-4.1.so.0' 'libgtk-3.so.0'; do
  grep -Fq -- "$want" <<<"$requires" || fail "rpm Requires is missing '$want': $requires"
done
rpmfiles="$(rpm -qpl --nosignature --dbpath "$rpmdb" "$rpm" 2>/dev/null)" || fail "rpm could not list $rpm"
grep -qx '/usr/bin/nimbus-desktop' <<<"$rpmfiles" || fail "rpm does not install /usr/bin/nimbus-desktop"
grep -Eq '^/usr/share/applications/[^/]+\.desktop$' <<<"$rpmfiles" || fail "rpm does not install a .desktop file"
grep -Eq '^/usr/share/icons/hicolor/.+/apps/.+\.png$' <<<"$rpmfiles" || fail "rpm does not install an icon"
grep -q '/LICENSE\.txt$' <<<"$rpmfiles" || fail "rpm does not install the license text"

echo "OK: $(basename "$deb") and $(basename "$rpm") have the expected dependencies and files"