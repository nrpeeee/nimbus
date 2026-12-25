This is an early release. Windows is the most tested platform. The Linux packages are built and smoke-tested automatically in CI and used by a tester. The ARM64 builds (Windows, Linux, and unsigned macOS Apple Silicon `.dmg`) are experimental: nobody has run them yet, so reports are welcome. The Android app and x64 Flatpak are built and attached automatically by CI; expect rough edges and please report them.

### What's new in 0.4.7 (December 25, 2026)

- **Nimbus Connect:** zero-URL cross-device playback handoff and companion remote across Desktop, Android TV, and Android Phone over offline LAN mDNS + pinned Ed25519 mutual TLS or ephemeral sync-server presence relay, with profile PIN lock enforcement on receivers.
- **Zero-knowledge extension vault & synced collections:** client-encrypted extension vault sync and synced per-profile collections/ratings.
- **Android TV playback parity & live source switcher:** playback brain parity, silent-track recovery, and in-player source switching on Android TV.
- **Swarm & debrid-cache stream ranking:** swarm- and debrid-cache-aware ranking with unified torrent recovery.
- **Nimbus OS boot splash:** updated Plymouth theme to use `logo.png`.

The full list is in [CHANGELOG.md](https://github.com/nrpeeee/nimbus/blob/main/CHANGELOG.md).

### Which file do I download?

| Your device | Download |
|---|---|
| **Windows 10/11** (almost every PC) | the file ending in **`x64-setup.exe`** (installer) |
| Windows, without installing | the **`portable`** zip for x64: unzip anywhere and run `Nimbus.exe` |
| Windows on ARM (Snapdragon laptops) | the file ending in **`arm64-setup.exe`**, or the arm64 portable zip |
| **Ubuntu 23.04+, Debian 12+, Mint 22+** | the **`.deb`** (`amd64` for most PCs, `arm64` for ARM) |
| **Fedora, openSUSE** | the **`.rpm`** |
| **Ubuntu 22.04, Mint 21**, or any x64 Linux with Flatpak | the file ending in **`.flatpak`** (x64 only) |
| Other Linux | the **`.AppImage`**: install libmpv first (`libmpv2`, `mpv-libs` or `mpv`) |
| Arch, Manjaro | build it with `packaging/arch/PKGBUILD` |
| **Spare laptop, mini-PC, or HTPC (Nimbus OS)** | build a bootable Debian 12 streaming appliance `.iso` with `packaging/nimbus-os/build-iso.sh` ([guide](https://github.com/nrpeeee/nimbus/blob/main/docs/NIMBUS-OS.md)) |
| **macOS (Apple Silicon — M1/M2/M3/M4)** | the file ending in **`aarch64.dmg`** (unsigned; drag `Nimbus.app` to Applications) |
| **Android phone, Android TV** (Android 7 or later) | the file ending in **`android.apk`** |

You can ignore the `.sig` files and `latest.json`. They're only used by the built-in updater.

### First run

- **Windows says "Windows protected your PC"?** The installer isn't code-signed yet, so click **More info → Run anyway**.
- **macOS says "Nimbus cannot be verified" or "is damaged"?** The macOS `.dmg` is unsigned and not notarized yet. After dragging `Nimbus.app` to **Applications**, either open **System Settings → Privacy & Security** and click **Open Anyway**, or run `xattr -cr /Applications/Nimbus.app` in Terminal.
- **Add an extension** under **Extensions**: paste a Stremio add-on or Nimbus provider manifest URL. Cinemeta (metadata only) is offered there as a starting point. Nimbus doesn't come with any content of its own.
- **Updates on Windows:** Settings → About → Check for updates. Updates are signed, and Nimbus only installs ones signed with the project's key.
- **Flatpak:** run `flatpak install --user ./Nimbus-*.flatpak` in the folder you downloaded it to. It gets the GNOME runtime from Flathub the first time. Ubuntu 22.04 and Mint 21 need this one, because their libmpv is too old for the `.deb`.
- **Android:** open the APK on the device and allow installs from that app when asked. If you have an older test build of Nimbus, uninstall it first, which deletes its data on that device.
- **The Flatpak, macOS `.dmg`, and Android app don't update themselves.** Download the new file from this page and install it over the old one.

### Licenses

Nimbus is GPL-3.0-or-later. `THIRD_PARTY_LICENSES.md` (below) lists every bundled library and its license. The Windows downloads include libmpv (mpv 0.42.0, commit 3138fc8eea); the source of it and the libraries inside it is in the [`deps-libmpv`](https://github.com/nrpeeee/nimbus/releases/tag/deps-libmpv) release. The macOS `.dmg`, Flatpak, and Android app include their own libmpv; [THIRD_PARTY_NOTICES.md](https://github.com/nrpeeee/nimbus/blob/main/THIRD_PARTY_NOTICES.md) links to the source of each part.
