The Windows `libmpv-2.dll` files go here, one per CPU. They're not committed.

    libmpv/x86_64/libmpv-2.dll    (Windows x64)
    libmpv/aarch64/libmpv-2.dll   (Windows ARM64)

Get them with `scripts\fetch-libmpv-windows.ps1 [-Arch x86_64|aarch64]`: it downloads the
pinned shinchiro/mpv-winbuild-cmake build from this repository's `deps-libmpv` release,
checks its SHA-256 and extracts just `libmpv-2.dll`. You only need the one for the CPU
you build for.

The build copies the DLL for the target CPU next to the exe
(`target\<triple>\release` when using `--target`) and the installer installs it
next to `Nimbus.exe`. Nimbus is GPLv3-or-later, so the GPL build is fine to
distribute. Which build is pinned, and where its source is: THIRD_PARTY_NOTICES.md.
