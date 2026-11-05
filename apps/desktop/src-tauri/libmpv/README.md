Put the Windows `libmpv-2.dll` files here, one per CPU. They're not committed.

    libmpv/x86_64/libmpv-2.dll    (Windows x64)
    libmpv/aarch64/libmpv-2.dll   (Windows ARM64)

Get each from the matching `mpv-dev-x86_64-*.7z` / `mpv-dev-aarch64-*.7z` build,
e.g. the releases of github.com/shinchiro/mpv-winbuild-cmake, and extract just
`libmpv-2.dll`. You only need the one for the CPU you build for.

The build copies the DLL for the target CPU next to the exe
(`target\<triple>\release` when using `--target`) and the installer installs it
next to `Nimbus.exe`. Nimbus is GPLv3-or-later, so the GPL build is fine to
distribute; use the LGPL variant if Nimbus is ever relicensed more permissively.
