## Nimbus 0.5.0 (build 50)

### What's new in 0.5.0 (December 25, 2026)

- **Swarm- & Debrid-Cache-Aware Stream Ranking + Unified Torrent Recovery:** Parses seeder counts and debrid cache indicators ([RD+], [TB+], ⚡ vs. uncached placeholders), checks free disk space before selecting torrents, and enables mid-stream auto-failover across both HTTP and torrent sources.
- **Android TV Playback Brain Parity:** Bridges non-blocking PlaybackStats and engine telemetry over UniFFI for empirical hardware-codec fallback, adds automatic failover when streams have video but zero audio tracks, adds mid-playback source switching at the current playhead, and adds device-local Torrent & Compatibility controls in Settings.
- **Zero-Knowledge Encrypted Extension Vault & Synced Collections:** Client-side PBKDF2 + AES-256-GCM encrypted extension backup/restore over self-hosted sync (while keeping per-device LAN host approvals local), plus first-class synced Collections and star ratings across Desktop and Android TV.
- **Nimbus Connect (Zero-Trust Handoff & Companion Remote):** Discovers and pairs Nimbus screens over offline LAN mDNS + pinned Ed25519 mutual TLS (with ephemeral Sync presence fallback) to hand off playback by ID—never raw URLs—and control playback or search from Desktop or Android Phone.
- **Home-Theater A/V Chain Mastery:** Adds HDMI/S/PDIF bitstream passthrough (AC-3, E-AC-3, DTS, DTS-HD, TrueHD), sink-aware audio stream ranking, and opt-in display refresh-rate matching on Desktop and Android TV.
- **Native Jellyfin Personal Media Provider:** Connects directly to self-hosted Jellyfin servers over SafeHttpClient with OS Keychain / Android Keystore token isolation, cross-ID stream merging (IMDb/TMDB/TVDB), and local-server direct-play ranking boosts.
- **Bounded Sliding-Window Torrent Storage & Loopback HLS Policy Proxy:** Streams large 4K remuxes on low-storage Android TVs via a metadata-pinned ring buffer, and routes HTTP/HLS .m3u8 streams through a DNS-pinned capability-token loopback proxy.
- **Container-Native Chapters, Offline Skip Intro & Android TV Live Channels:** Reads embedded container chapters for scrub-bar markers and zero-cloud Skip Intro/Credits pills, and brings Live TV channels with Now/Next EPG metadata and D-pad channel zapping to Android TV.
- **Nimbus OS (Debian 13 A/B + RAUC):** Ships compressed hybrid UEFI + Legacy BIOS A/B disk images (`.img.xz`) and signed RAUC update bundles (`.raucb`) with automatic GRUB fallback and `logo.png` Plymouth boot splash.
