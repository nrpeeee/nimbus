#!/usr/bin/env bash
# Generate the full third-party license list for a desktop release (THIRD_PARTY_LICENSES.md).
# Needs cargo-about (`cargo install cargo-about --locked --features cli`), pnpm and Node, and
# `pnpm install` already run in apps/desktop.
# Usage: scripts/third-party-notices.sh [output-file]
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-THIRD_PARTY_LICENSES.md}"
{
  cat THIRD_PARTY_NOTICES.md
  echo
  # The desktop app with its default features (torrent included): what the installers contain.
  cargo about generate -c scripts/about/about.toml --manifest-path apps/desktop/src-tauri/Cargo.toml scripts/about/about.hbs
  echo
  node scripts/npm-licenses.mjs
} >"$out"
echo "wrote $out"
