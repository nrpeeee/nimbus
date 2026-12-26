# Nimbus OS — Dedicated Appliance-Mode Streaming Linux (Debian 13 A/B)

**Nimbus OS** turns any spare 64-bit (`x86_64`) laptop, mini-PC, or HTPC into a dedicated living-room streaming box. It boots straight into **Nimbus Desktop** fullscreen (`NIMBUS_KIOSK=1`) on a read-only **Debian 13 (`trixie`)** rootfs with **atomic A/B updates via signed RAUC bundles (`.raucb`)** and automatic **GRUB fallback** on both **UEFI** and **Legacy BIOS**.

> The legacy Debian 12 (`bookworm`) `live-build` ISO pipeline is preserved in git at tag `nimbus-os-deb12-final`.

---

## Architecture Overview

| Partition | `PARTLABEL` | Default Size | FS | Mountpoint | Role |
|---|---|---|---|---|---|
| `p1` | `bios_grub` | 2 MiB | none | — | GRUB `i386-pc` `core.img` (Legacy BIOS) |
| `p2` | `NIMBUS_EFI` | 512 MiB | FAT32 | `/boot/efi` | UEFI `BOOTX64.EFI` + shared `/boot/efi/grub/` (`grub.cfg`, `grubenv`) |
| `p3` | `rootfs_a` | 4 GiB (configurable) | ext4 (`ro`) | `/` (Slot A) | RAUC `rootfs.0` — immutable rootfs + kernel + initrd |
| `p4` | `rootfs_b` | 4 GiB (configurable) | ext4 (`ro`) | `/` (Slot B) | RAUC `rootfs.1` — equal-sized inactive/active slot |
| `p5` | `NIMBUS_DATA` | Rest of disk | ext4 (`rw,noatime`) | `/data` | Persistent `/home/nimbus`, Wi-Fi, Bluetooth, `machine-id`, logs, RAUC status |

- **Single update path:** Signed `.raucb` bundles installed via `rauc install` (scheduled daily by `nimbus-rauc-update.timer`). `unattended-upgrades`, in-place `dpkg -i`, and `tauri_plugin_updater` (when `NIMBUS_KIOSK=1`) are disabled.
- **Hybrid UEFI + Legacy BIOS fallback:** Both `x86_64-efi` (via `EFI/BOOT/grub.cfg`) and `i386-pc` resolve `NIMBUS_EFI` and share `/boot/efi/grub/grubenv`. GRUB selects the first slot in `$ORDER` with `*_OK=1` and `*_TRY=0`, writes `*_TRY=1`, and boots it (with a fallback to any `*_OK=1` slot, then Slot A, so the system never drops to a dead `grub>` prompt).
- **Boot-health confirmation:** `nimbus-boot-health.service` verifies `/data`, bind mounts, core services (`dbus`, `NetworkManager`, `systemd-logind`, `rauc`), and kiosk stability before calling `rauc status mark-good` (resetting `*_TRY=0`). On failure of an unconfirmed slot, it calls `rauc status mark-bad` and reboots **only if the other slot has `*_OK=1`**.
- **Persistent `/data` separation:** `nimbus-data-init.service` runs after `data.mount` and before `local-fs.target`, `systemd-journal-flush.service`, `dbus.service`, `NetworkManager.service`, `bluetooth.service`, `seatd.service`, `rauc.service`, and `getty@tty1.service`. `nimbus-kiosk-session` pins `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, and `MESA_SHADER_CACHE_DIR` under `/data/home/nimbus/`.

---

## 1. Building Nimbus OS (Image + Signed RAUC Bundle)

Run on a Debian/Ubuntu/WSL2 `x86_64` host:

```bash
sudo apt-get update
sudo apt-get install -y \
  mmdebstrap rauc squashfs-tools dosfstools e2fsprogs parted gdisk \
  grub2-common grub-pc-bin grub-efi-amd64-bin openssl curl jq dpkg-dev \
  qemu-system-x86 ovmf python3
```

### Build a local dev image (auto-generates self-signed RAUC dev certs)

```bash
sudo packaging/nimbus-os/build-image.sh \
  --version 0.5.0 \
  --dev-certs
```

Pass `--slot-size-gib 6` (or `NIMBUS_SLOT_SIZE_GIB=6`) to allocate 6 GiB per A/B slot on larger SSDs, or `--deb path/to/Nimbus_0.5.0_amd64.deb` to use a local `.deb` instead of downloading from GitHub Releases.

Outputs in `dist/nimbus-os/`:
- `Nimbus-OS-<version>-amd64.img` (+ `.sha256`) — hybrid UEFI + Legacy BIOS GPT disk image
- `Nimbus-OS-<version>-amd64.raucb` (+ `.sha256`) — signed RAUC update bundle

### Build with production RAUC keys

```bash
sudo packaging/nimbus-os/build-image.sh \
  --version 0.5.0 \
  --cert /path/to/release.cert.pem \
  --key /path/to/release.key.pem \
  --keyring /path/to/ca.cert.pem
```

On GitHub Actions, `.github/workflows/nimbus-os-release.yml` automates signed builds using repository secrets `RAUC_CERT_PEM`, `RAUC_KEY_PEM`, and `RAUC_CA_CERT_PEM` and is invoked automatically by `.github/workflows/release.yml` for every `v*` tag. Release disk images are compressed with `xz` (`Nimbus-OS-<version>-amd64.img.xz`) to fit within GitHub Releases' 2 GiB per-asset limit, alongside `.img.xz.sha256`, `.img.sha256`, `.raucb`, and `.raucb.sha256`.

### Dry-run validation (no root required)

```bash
packaging/nimbus-os/build-image.sh --dry-run
packaging/nimbus-os/build-image.sh --dry-run --slot-size-gib 6
packaging/nimbus-os/test-qemu.sh --dry-run --mode both
```

---

## 2. Automated QEMU Fallback Test (UEFI + Legacy BIOS)

Build a headless test image, a healthy upgrade bundle, and a deliberately broken rollback bundle:

```bash
sudo packaging/nimbus-os/build-image.sh --version 0.5.0 --dev-certs --headless-test
sudo packaging/nimbus-os/build-image.sh --version 0.5.1 --dev-certs --bundle-only
sudo packaging/nimbus-os/build-image.sh --version 0.5.2-bad --dev-certs --bundle-only --force-health-fail
```

Run the automated 3-phase verifier (`test-qemu-auto.py`) against fresh disposable copies of the image in both UEFI (OVMF) and Legacy BIOS (SeaBIOS) modes:

```bash
sudo packaging/nimbus-os/test-qemu.sh \
  --auto \
  --mode both \
  --cpus 4 \
  --memory 2048 \
  --image dist/nimbus-os/Nimbus-OS-0.5.0-amd64.img \
  --good-bundle dist/nimbus-os/Nimbus-OS-0.5.1-amd64.raucb \
  --bad-bundle dist/nimbus-os/Nimbus-OS-0.5.2-bad-amd64.raucb
```

This verifies in both firmwares:
1. **Phase 1:** Booted from `rootfs.0` (A) `good`, `/` is `ro`, `/data` is `rw`, write `persist-ok` sentinel.
2. **Phase 2:** Download & `rauc install` `0.5.1`, reboot into `rootfs.1` (B) `good`, `ORDER=B A`, `B_OK=1`, `B_TRY=0`, and `persist-ok` intact.
3. **Phase 3:** Download & `rauc install` `0.5.2-bad`, reboot into broken Slot A, auto-fallback back to `rootfs.1` (B) `good`, `rootfs.0` (A) `bad`, `A_OK=0`, `B_OK=1`, and `persist-ok` intact.

---

## 3. Installing onto an Internal SSD/HDD

If you downloaded `Nimbus-OS-<version>-amd64.img.xz` from GitHub Releases, verify its checksum and decompress it first (or flash the `.img.xz` directly with Balena Etcher / Rufus, which decompress `.xz` on the fly):

```bash
sha256sum -c Nimbus-OS-0.5.0-amd64.img.xz.sha256
unxz Nimbus-OS-0.5.0-amd64.img.xz
sha256sum -c Nimbus-OS-0.5.0-amd64.img.sha256
```

Flash `Nimbus-OS-<version>-amd64.img` directly with Balena Etcher / Rufus / `dd`, or use the interactive installer from a secondary disk:

```bash
sudo install-nimbus-os --image /path/to/Nimbus-OS-0.5.0-amd64.img
```

`install-nimbus-os` hides the currently booted disk, prompts for `YES` confirmation, writes the GPT image, relocates the backup GPT header (`sgdisk -e`), and expands partition 5 (`/data`) to fill the drive.

---

## 4. Operations & Troubleshooting

- **Recovery terminal:** Press `Ctrl+Alt+F2` (login `nimbus` / `nimbus`); `Ctrl+Alt+F1` returns to the kiosk. Passwordless autologin is restricted to `tty1` only.
- **Check A/B slot status:** `sudo rauc status` and `sudo grub-editenv /boot/efi/grub/grubenv list`.
- **Manual bundle update:** `sudo rauc install /path/to/Nimbus-OS-<ver>-amd64.raucb && sudo reboot`.
- **Manual update check:** `sudo /usr/local/sbin/nimbus-rauc-update`.
- **Kiosk session log:** `/data/home/nimbus/.local/share/nimbus/kiosk-session.log` (bind-mounted at `/home/nimbus/.local/share/nimbus/kiosk-session.log`).
- **Security note before public release:** The image currently adds `nimbus` to the `sudo` group with default password `nimbus` for recovery/QEMU convenience; remove or lock down default credentials before shipping public appliance images.
