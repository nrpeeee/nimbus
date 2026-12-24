#!/usr/bin/env bash
# Build a Flatpak from a .deb made by `pnpm tauri build --bundles deb`.
# Usage: packaging/flatpak/build.sh [path/to/nimbus.deb]   (default: the one in target/release/bundle/deb)
# Needs flatpak and flatpak-builder. The runtime and SDK come from Flathub, installed for this user only.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
for tool in flatpak flatpak-builder; do
  command -v "$tool" >/dev/null || fail "$tool is not installed"
done

deb="${1:-}"
if [[ -z "$deb" ]]; then
  mapfile -t debs < <(find "$root/target/release/bundle/deb" -maxdepth 1 -name '*.deb' 2>/dev/null)
  (( ${#debs[@]} == 1 )) || fail "expected one .deb in target/release/bundle/deb, found ${#debs[@]}; pass the path"
  deb="${debs[0]}"
fi
[[ -f "$deb" ]] || fail "not found: $deb"
cp -- "$deb" "$here/nimbus.deb"

out="$root/target/flatpak"
mkdir -p "$out"
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --force-clean --install-deps-from=flathub \
  --state-dir="$out/state" --repo="$out/repo" "$out/build" "$here/dev.nimbus.media.yaml"
flatpak build-bundle "$out/repo" "$out/nimbus.flatpak" dev.nimbus.media \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
echo "Built $out/nimbus.flatpak"
echo "Install it with: flatpak install --user $out/nimbus.flatpak"
