# Contributing to Nimbus

Thanks for looking. Nimbus is a small project, so a short issue before a large change saves everyone time.

## Reporting a bug

Use the **Bug report** issue form. The most useful thing you can attach is the in-app diagnostic report:

1. In Nimbus open **Settings → About → Diagnostics → Report a problem…** (during playback you can also press **I** for the stats panel and use it from there).
2. Describe what happened, read the preview, then choose **Copy and save** or **Save only**.
3. Paste the report into the issue.

The report is redacted by the app (add-on paths, tokens and similar are removed) and is never sent anywhere automatically. Still read it before you post it publicly. Don't attach your database, and never post an add-on URL that contains a personal key.

Security problems: please don't open a public issue. Use [private vulnerability reporting](https://github.com/nrpeeee/nimbus/security/advisories/new). How Nimbus handles security is described in [docs/SECURITY.md](docs/SECURITY.md).

## Building and testing

See [docs/BUILDING.md](docs/BUILDING.md) for toolchains and libmpv. The short version:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cd apps/desktop && pnpm install && pnpm typecheck && pnpm test
```

To try the app without any real add-on, run `cargo run -p nimbus-test-fixtures` and add `http://127.0.0.1:7878/stremio/manifest.json` under Add-ons. For UI work in a normal browser, see "UI in a normal browser" in the [README](README.md#try-it).

## Pull requests

- Keep a change focused, and add or update a test when behavior changes.
- CI runs rustfmt, clippy with warnings denied, the Rust tests, the frontend tests and `cargo audit`; run them locally first.
- Commands exposed to the UI appear in several places (Tauri handler, capabilities, the dispatch table, `api.ts`, `Core.kt`); a test checks they agree.
- Use US English spelling and en-US dates and times in the UI.
- Screenshots in `docs/screenshots/` must only show the built-in test provider's fictional catalog, never real artwork or titles.
- Update `CHANGELOG.md` under **Unreleased** for anything a user would notice.

## License

By contributing you agree that your work is licensed under the project's license, GPL-3.0-or-later.
