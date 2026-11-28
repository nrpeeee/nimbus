#!/usr/bin/env bash
# Generate the full third-party license list for a desktop release (THIRD_PARTY_LICENSES.md).
# Needs cargo-about (`cargo install cargo-about --locked --features cli`), pnpm and Node, and
# `pnpm install` already run in apps/desktop.
# Usage: scripts/third-party-notices.sh [output-file]
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ $# -ge 1 ]]; then
  case "$1" in
    /*) out="$1" ;;
    *)  out="$PWD/$1" ;;
  esac
else
  out="$repo_root/THIRD_PARTY_LICENSES.md"
fi

cd "$repo_root"
[[ -f THIRD_PARTY_NOTICES.md ]] || { echo "missing THIRD_PARTY_NOTICES.md" >&2; exit 1; }
[[ -d apps/desktop/node_modules ]] || { echo "run 'pnpm install' in apps/desktop first" >&2; exit 1; }

tmp="$(mktemp "${out}.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
{
  cat THIRD_PARTY_NOTICES.md
  echo
  # The desktop app with its default features (torrent included): what the installers contain.
  cargo about generate -c scripts/about/about.toml --manifest-path apps/desktop/src-tauri/Cargo.toml scripts/about/about.hbs
  echo
  node scripts/npm-licenses.mjs
} >"$tmp"
mv "$tmp" "$out"
trap - EXIT
echo "wrote $out"