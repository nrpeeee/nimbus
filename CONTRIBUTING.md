# Contributing to Nimbus

Thanks for taking a look. Nimbus is a small project, so if you're planning a big change, please open a short issue first. It saves everyone time.

## Reporting a bug

Please use the **Bug report** issue form. The most helpful thing you can add is the in-app diagnostic report:

1. In Nimbus open **Settings → About → Diagnostics → Report a problem…** (during playback you can also press **I** for the stats panel and use it from there).
2. Describe what happened, read the preview, then choose **Copy and save** or **Save only**.
3. Paste the report into the issue.

The app redacts the report (extension paths, tokens and similar are removed) and never sends it anywhere on its own. Still, read it before you post it publicly. Please don't attach your database, and never post an extension URL that contains a personal key.

If you've found a security problem, please don't open a public issue. Report it privately through [private vulnerability reporting](https://github.com/nrpeeee/nimbus/security/advisories/new). How Nimbus handles security is described in [docs/SECURITY.md](docs/SECURITY.md).

## Building and testing

See [docs/BUILDING.md](docs/BUILDING.md) for toolchains and libmpv. The short version:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
eval "$(scripts/test-postgres.sh)" && cargo test -p nimbus-sync-server -p nimbus-application   # sync against real PostgreSQL
cd apps/desktop && pnpm install && pnpm typecheck && pnpm test
cd apps/android-tv && ./gradlew testDebugUnitTest   # needs a host build of the core; see docs/BUILDING.md
```

To try the app without any real extension, run `cargo run -p nimbus-test-fixtures` and add `http://127.0.0.1:7878/stremio/manifest.json` under Extensions. For UI work in a normal browser, see "UI in a normal browser" in the [README](README.md#the-ui-in-a-normal-browser-for-development).

## Generated Kotlin bindings

`apps/android-tv/app/src/main/java/dev/nimbus/ffi/nimbus_ffi.kt` is generated from `crates/ffi` by UniFFI. Don't edit it by hand. After changing the FFI surface, regenerate and commit it (CI fails if it is out of date):

```bash
cargo build -p nimbus-ffi
cargo run -q -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
  --library target/debug/libnimbus_ffi.so --language kotlin --no-format \
  --out-dir apps/android-tv/app/src/main/java
```

(Use `libnimbus_ffi.dylib` on macOS or `nimbus_ffi.dll` on Windows.) The `phone/` package next to the TV screens in the same app is the phone UI; one Android app serves both.

## Pull requests

- Keep a change focused, and add or update a test when behavior changes.
- CI runs rustfmt, clippy with warnings denied, the Rust tests (including sync against PostgreSQL), the frontend tests, the Android build and unit tests, and `cargo audit`; run what your change touches locally first.
- Commands exposed to the UI appear in several places (Tauri handler, capabilities, the dispatch table, `api.ts`, `Core.kt`); a test checks they agree.
- Use US English spelling and en-US dates and times in the UI.
- Screenshots in `docs/screenshots/` must only show the built-in test provider's fictional catalog, never real artwork or titles.
- Update `CHANGELOG.md` under **Unreleased** for anything a user would notice.

## License

By contributing you agree that your work is licensed under the project's license, GPL-3.0-or-later.
