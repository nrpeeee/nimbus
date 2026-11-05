# ADR 0001: Load libmpv at runtime

**Status:** accepted

## Context
Linking libmpv at build time makes every developer and CI job install mpv development files, and a missing DLL on Windows stops the app from starting at all.

## Decision
Resolve the dozen libmpv entry points with `libloading` the first time the player is used. Look in `NIMBUS_LIBMPV`, then next to the executable, then the system path. Require client API 2.x.

## Consequences
- The app builds everywhere and starts without libmpv; the UI shows "libmpv missing" with instructions.
- The FFI surface is small and written by hand (`crates/playback-mpv/src/ffi.rs`). Struct layouts follow `client.h` for API 2.x.
- Packaging must still ship or document libmpv per platform.
