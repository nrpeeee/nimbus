This is an early release. Windows is the most tested platform. The Linux packages are built and smoke-tested automatically in CI, and the Android TV app isn't on Releases yet.

### Which file do I download?

| Your computer | Download |
|---|---|
| **Windows 10/11** (almost every PC) | the file ending in **`x64-setup.exe`** (installer) |
| Windows, without installing | the **`portable`** zip for x64: unzip anywhere and run `Nimbus.exe` |
| Windows on ARM (Snapdragon laptops) | the file ending in **`arm64-setup.exe`**, or the arm64 portable zip |
| **Ubuntu 23.04+, Debian 12+, Mint 22+** | the **`.deb`** (`amd64` for most PCs, `arm64` for ARM) |
| **Fedora, openSUSE** | the **`.rpm`** |
| Other Linux | the **`.AppImage`**: install libmpv first (`libmpv2`, `mpv-libs` or `mpv`) |
| Arch, Manjaro | build it with `packaging/arch/PKGBUILD` |

You can ignore the `.sig` files and `latest.json`. They're only used by the built-in updater.

### First run

- **Windows says "Windows protected your PC"?** The installer isn't code-signed yet, so click **More info → Run anyway**.
- **Add an add-on** under **Add-ons**: paste a Stremio add-on or Nimbus provider manifest URL. Cinemeta (metadata only) is offered there as a starting point. Nimbus doesn't come with any content of its own.
- **Updates:** Settings → About → Check for updates. Updates are signed, and Nimbus only installs ones signed with the project's key.
- **Ubuntu 22.04 / Mint 21:** their libmpv is too old for Nimbus, so the `.deb` won't install there. A Flatpak is planned.

### Licenses

Nimbus is GPL-3.0-or-later. `THIRD_PARTY_LICENSES.md` (below) lists every bundled library and its license. The Windows downloads include libmpv (mpv 0.42.0, commit 3138fc8eea); its source is in the [`deps-libmpv`](https://github.com/nrpeeee/nimbus/releases/tag/deps-libmpv) release.
