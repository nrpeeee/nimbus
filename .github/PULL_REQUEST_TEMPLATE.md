## What and why

<!-- A sentence or two. Link the issue if there is one. -->

## Checklist

- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] Desktop UI changed: `pnpm typecheck` and `pnpm test` pass in `apps/desktop`
- [ ] `crates/ffi` changed: Kotlin bindings regenerated (see CONTRIBUTING.md) and committed
- [ ] A command was added or renamed: Tauri handler, capabilities, dispatch table, `api.ts` and `Core.kt` agree
- [ ] Works on the platforms it touches (desktop, Android TV or phone, sync server)
- [ ] User-visible change: added to `CHANGELOG.md` under **Unreleased**
- [ ] Screenshots, if any, show only the built-in test provider's catalog
