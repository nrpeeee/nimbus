# Operations

Everything needed to install, upgrade, back up, restore and remove Nimbus, on each piece. Nothing here needs anything that isn't written down on this page or in [BUILDING.md](BUILDING.md) and [SYNC.md](SYNC.md).

## What lives where

| | Data | Secrets |
|---|---|---|
| Desktop (Windows) | `%APPDATA%\dev.nimbus.media\` — `nimbus.db` (+ `-wal`, `-shm`), `crash-reports\`, `logs\`, `diagnostics\`, window position | Windows Credential Manager (`dev.nimbus.media`: sync refresh token, Jellyfin tokens) |
| Desktop (Linux) | `~/.local/share/dev.nimbus.media/` | Secret Service (GNOME Keyring/KWallet); without one, an **AES-256-GCM** encrypted fallback file (machine-bound HKDF-SHA256 key, `0700`/`0600` permissions) in the data folder |
| Desktop (macOS) | `~/Library/Application Support/dev.nimbus.media/` | Keychain (sync refresh token, Jellyfin tokens) |
| Android TV / Phone | App-private storage `files/nimbus/` (database, crash reports) | Ciphertext in app-private preferences; key in the Android Keystore (sync refresh token, Jellyfin tokens) |
| Sync server | PostgreSQL volume `pgdata` | None (it validates tokens with the identity provider's public keys; Extension Vault blobs are client-encrypted ciphertext) |

Settings → About shows the desktop data folder.

## Install

- **Windows**: run the `Nimbus_x.y.z_x64-setup.exe` installer. `libmpv-2.dll` is installed next to `Nimbus.exe`. Unsigned builds show a SmartScreen prompt ("More info → Run anyway").
- **Linux**: Debian/Ubuntu `sudo apt install ./Nimbus_x.y.z_amd64.deb` (pulls `libmpv2`), Fedora/CentOS/RHEL/openSUSE `sudo dnf install ./Nimbus-x.y.z-1.x86_64.rpm`, Flatpak `flatpak install --user Nimbus-*.flatpak`, the AppImage after installing `libmpv`, or `cd packaging/arch && makepkg -si` on Arch/Manjaro.
- **Nimbus OS**: download `Nimbus-OS-<version>-amd64.img.xz` from Releases, decompress with `unxz` (or flash directly in Balena Etcher / Rufus), and see [NIMBUS-OS.md](NIMBUS-OS.md). Updates arrive automatically via signed RAUC `.raucb` bundles into the inactive A/B slot.
- **Android TV**: `adb install -r nimbus-tv-x.y.z.apk` (see BUILDING.md for enabling debugging).
- **Sync server** (optional): SYNC.md → "Running a server".

## Upgrade

- **Apps**: install the new version over the old one. The local database upgrades itself on first start: each schema step runs in its own transaction, so an interrupted upgrade leaves the previous version intact and is retried on the next start. A database from a *newer* version is refused rather than modified (downgrades aren't supported; restore a backup instead).
- **Android signing**: an APK only installs over one signed with the same key. Moving from the debug-signed builds to your own release key means uninstalling once (which deletes the TV's local library; sign in to sync first and it comes back).
- **Sync server**: `git pull && docker compose up -d --build`. Migrations run on start. Back up first (below).

Tested: a 0.1 database (schema 1, with favorites, hidden progress, settings and unsent changes) upgrades to schema 2 with nothing lost, then works offline, signs in and syncs to a second device (`an_upgraded_install_works_offline_then_syncs`).

## Crash safety

Every change and its sync entry are written in one SQLite transaction in WAL mode. Tested by killing a writer process with SIGKILL mid-stream, repeatedly: the database always reopens, passes `PRAGMA integrity_check`, and has a sync entry for every saved change (`killed_writer_leaves_a_consistent_database`).

## Crash reports

A crash writes a plain-text report to `crash-reports/` in the data folder. Before writing, URLs are cut down to host and harmless path, and JWTs, bearer tokens, `token=`/`api_key=`-style values, long key-like strings and your home folder are replaced. Nothing is sent anywhere.

- **Desktop**: Settings → About → Crash reports → **Copy latest** / **Delete all**.
- **Android TV**: Settings → About shows the count and **Delete all**. To read them: `adb shell run-as dev.nimbus.media.tv ls files/nimbus/crash-reports` and `adb shell run-as dev.nimbus.media.tv cat files/nimbus/crash-reports/<file>` (works for debuggable builds; release builds: use sync and reproduce on desktop, or build a debug APK).

The last 10 reports are kept.

## Profiles

On Android TV the same profiles exist on the TV itself (its own data, never shared with the desktop's): "Who's watching?" at start-up, **Switch profile** at the bottom of the side menu, and Settings → Profiles to add, lock and delete them.

Settings → Profiles. The main profile is the original: its data is the main database (`nimbus.db`), exactly as before profiles existed, so nothing was migrated. Each extra profile is one file, `profiles/<id>.db` (plus `-wal`/`-shm` while open), in the data folder; deleting a profile in Settings deletes its file. To back a profile up, copy its file while Nimbus is closed. A profile starts with a copy of the main profile's settings, then keeps its own. PINs are salted and hashed in the main database, with five wrong tries locking the check for 30 seconds; they are a convenience lock, not protection against someone who can read the files. If **Ask who's watching** is on (the default) and there is more than one profile, the picker shows at every start.

## Diagnostic report

**Desktop: Settings → About → Diagnostics → Report a problem…** (also in the stats panel, key `I`, during playback) opens a dialog: describe what happened (optional, up to 4,000 characters, redacted like everything else), read the exact report that will be saved in the preview, then choose Copy and save or Save only. Typing in the dialog never pauses or seeks the video behind it. The report is one text file, with your description at the top. It contains: OS, CPU, memory and graphics adapters (on Windows also how busy the GPU is with this app's work, sampled for a second), the player engine and what is playing (decoder, codec, resolution, bitrate, dropped frames), the codecs this device has been seen struggling with, the settings on this device, each extension's name, version, host (never the path) and recent speed and failures, the last 40 extension requests, the latest crash report, and the end of the log. The same redaction as crash reports runs over the whole file. It is saved in `diagnostics/` in the data folder (the last 5 are kept) and never sent anywhere.

The log is `logs/nimbus.log` in the data folder: two files of at most 2 MiB (`nimbus.log` and `nimbus.log.1`). It can contain extension addresses, so share the report rather than the raw log. Set `NIMBUS_LOG=debug` for more detail.

While a video plays on desktop, press **I** for a live stats panel.

## Back up and restore

**Desktop**: quit Nimbus, copy `nimbus.db` (and `nimbus.db-wal` if present) from the data folder. Restore by copying it back while Nimbus is closed. Sync-signed-in? You don't need a backup for your library: signing in again on a fresh install downloads it.

**Sync server**:

```bash
cd deploy/sync
docker compose exec db pg_dump -U nimbus -Fc nimbus > nimbus-$(date +%F).dump        # back up
docker compose exec -T db pg_restore -U nimbus -d nimbus --clean --if-exists < nimbus-YYYY-MM-DD.dump   # restore
```

Restoring an older server backup is safe for clients: devices merge by event time, so anything newer they still have locally is pushed again on their next sync. Devices registered after the backup was taken have to sign in again.

Back up the identity provider too (its own docs); without it nobody can sign in, but no synced data is lost.

## Account and data deletion

- **Delete the cloud copy**: any signed-in device → Settings → Sync → **Delete cloud data**. One transaction removes every favorite, progress row, setting, device registration and idempotency record for the account, plus the account row; an `account_deletion_jobs` row records that a deletion happened, with no identifying data. All devices are signed out and keep their own libraries.
- **Delete one device's access**: Settings → Sync → Devices → Remove. Its id is retired; its local library stays.
- **Delete the account itself**: that's the identity provider's account; delete it there (e.g. authentik's admin). Do "Delete cloud data" first, or the server keeps the data until someone with that login deletes it.
- **Server operator removing a user** without their device: `docker compose exec db psql -U nimbus -c "DELETE FROM users WHERE issuer='…' AND subject='…'"` (cascades to all their rows).

## Uninstall

1. If signed in to sync, **Sign out** first: that removes the refresh token from the OS credential store and the device from your account.
2. Remove the app:
   - **Windows**: Settings → Apps → Nimbus → Uninstall. Tick **Delete the application data** to remove `%APPDATA%\dev.nimbus.media` too. If you skipped step 1, also delete `dev.nimbus.media` in Credential Manager → Windows Credentials.
   - **Linux**: `sudo apt remove nimbus`, then `rm -rf ~/.local/share/dev.nimbus.media ~/.config/dev.nimbus.media`.
   - **Android TV**: Settings → Apps → Nimbus → Uninstall (or `adb uninstall dev.nimbus.media.tv`). The database, crash reports and the Keystore key all go with it.
3. **Sync server**: `docker compose down -v` deletes the containers and the database volume. Remove the reverse-proxy entry and the identity-provider client.

Nimbus installs no services, scheduled tasks, drivers or browser extensions, and writes nothing outside the places in the table above.

## Release checklist

1. `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`, then `cargo audit --ignore RUSTSEC-2026-0293 --ignore RUSTSEC-2023-0071` (the same ignores as CI).
2. `eval "$(scripts/test-postgres.sh)" && cargo test --workspace` (includes the sync, upgrade and crash tests)
3. `cd apps/desktop && pnpm typecheck && pnpm build`
4. `cd apps/android-tv && ./gradlew testDebugUnitTest` (after `cargo build -p nimbus-ffi -p nimbus-test-fixtures`)
5. Bump the version: `node scripts/version.mjs set <x.y.z>` (updates `version.json`, `Cargo.toml`, `apps/desktop/package.json`, `tauri.conf.json` and the Flatpak's metainfo, with today as its release date), then `node scripts/version.mjs bump` for the build number (Android's `versionCode`) and `cargo update --workspace` for `Cargo.lock`. Add the release to `CHANGELOG.md`. Commit, push and wait for CI to pass before tagging: the release workflow publishes without waiting for it.
6. Windows: `libmpv-2.dll` in `apps/desktop/src-tauri/libmpv/x86_64/` (and `aarch64/` for ARM64; see BUILDING.md), then `pnpm tauri build --bundles nsis`. Install it, check `libmpv-2.dll` sits next to `Nimbus.exe`, play the test video.
7. Android: release builds **fail closed** without keystore credentials (`keystore.properties` or `NIMBUS_KEYSTORE*`). Configure your release key (BUILDING.md), run `scripts/build-android.sh`, then `scripts/verify-apk.sh <apk>` (must not say "DEBUG key" for a public release). For a tagged release, `android-release.yml` signs with repository secrets and verifies the exact release certificate SHA-256; `rust-ci.yml` alone passes `-Pnimbus.allowDebugReleaseSigning=true`.
8. Tagged release publish order: `.github/workflows/release.yml` builds desktop packages, Flatpak, signed Android APK, license notices, and **Nimbus OS** (`.img.xz` + `.raucb` from the `linux-x64-deb` artifact), uploading assets to the draft release; `publish` flips `draft=false` only after all required jobs (including `nimbus-os`) succeed.
9. Sync server: `docker build -f deploy/sync/Dockerfile .`, deploy, `curl https://<server>/healthz`.
