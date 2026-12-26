# Vendored Patch: `librqbit-dualstack-sockets`

- **Upstream crate:** `librqbit-dualstack-sockets`
- **Upstream version:** `0.7.0`
- **Upstream repository:** <https://github.com/ikatson/librqbit-dualstack-sockets>
- **License:** `Apache-2.0` (preserved in `LICENSE`)

## Summary of Nimbus Patch

Upstream `librqbit-dualstack-sockets 0.7.0` implements `BindDevice` on Linux/Android (`SO_BINDTODEVICE`) and macOS (`IP_BOUND_IF` / `IPV6_BOUND_IF`), but stubs out Windows with `Error::BindDeviceNotSupported`.

This vendored patch adds Windows kernel-level interface pinning in `src/bind_device.rs` without altering Linux, macOS, or Android behavior:

1. **Dependency (`Cargo.toml`):** Added `windows-sys = "0.59"` under `[target.'cfg(windows)'.dependencies]` with minimal features:
   - `Win32_NetworkManagement_IpHelper`
   - `Win32_NetworkManagement_Ndis`
   - `Win32_Networking_WinSock`
2. **Interface resolution (`BindDevice::new_from_name` on Windows):**
   - Resolves the Windows `InterfaceAlias` (e.g., `"wgpia0"`, `"Ethernet"`) via `ConvertInterfaceAliasToLuid` followed by `ConvertInterfaceLuidToIndex`.
   - Fails closed with `Error::BindDeviceInvalid` / `Error::BindDeviceInvalidError` if the name is empty/invalid, the adapter does not exist, or the index resolves to `0`.
   - Stores the non-zero interface index (`NonZeroU32`) and original adapter name (also exposed via `Display`, `Debug`, `name()`, and `index()`).
3. **Socket binding (`BindDevice::bind_sref` on Windows):**
   - Calls Winsock `setsockopt` on `sref.as_raw_socket()` prior to `bind`/`connect`:
     - IPv4 sockets: sets `IPPROTO_IP` / `IP_UNICAST_IF` using `index.get().to_be()` (**network byte order**).
     - IPv6 sockets: sets `IPPROTO_IPV6` / `IPV6_UNICAST_IF` using `index.get()` (**host byte order**).
     - Dual-stack IPv6 sockets (`!sref.only_v6().unwrap_or(false)`): additionally sets `IPPROTO_IP` / `IP_UNICAST_IF` (network byte order) so IPv4-mapped peers are also pinned.
   - Propagates any `SOCKET_ERROR` via `std::io::Error::from_raw_os_error(WSAGetLastError())` — never silently ignores bind failures.
4. **Tests (`src/bind_device/tests.rs`):**
   - Added Windows-gated unit tests verifying nonexistent adapter rejection, valid adapter lookup, and `IP_UNICAST_IF` / `IPV6_UNICAST_IF` socket option round-trips for IPv4, IPv6-only, and dual-stack sockets.

## Upgrade Notes

When upgrading `librqbit` / `librqbit-dualstack-sockets`, check whether upstream has merged Windows `IP_UNICAST_IF` / `IPV6_UNICAST_IF` support. If so, remove `[patch.crates-io].librqbit-dualstack-sockets` and delete `vendor/librqbit-dualstack-sockets/`.
