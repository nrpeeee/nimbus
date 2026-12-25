# Nimbus OS — Dedicated Appliance-Mode Streaming Linux

**Nimbus OS** is an instant, zero-bloat way to turn any spare 64-bit (x86_64) laptop, mini-PC, or HTPC into a dedicated living-room streaming box (similar to LibreELEC/Kodi or SteamOS). When you press the power button, it boots straight into **Nimbus Desktop** fullscreen (`NIMBUS_KIOSK=1`) with zero desktop overhead, full hardware video decoding, and built-in Wi-Fi, Bluetooth, display, audio, and power controls.

## What's Inside

- **Zero-desktop boot:** Passwordless TTY1 login straight into `cage` (Wayland single-application kiosk compositor) running `NIMBUS_KIOSK=1 /usr/bin/nimbus`, with an automatic restart loop and a calm dark boot splash (`#141415`).
- **Broad spare-hardware support:** Debian 12 (*bookworm*) kernel with `firmware-iwlwifi`, `firmware-realtek`, `firmware-brcm80211`, `firmware-atheros`, `firmware-amd-graphics`, Intel & AMD microcode, full Mesa/Intel VA-API hardware video decoding (`mesa-va-drivers`, `intel-media-va-driver`, `i965-va-driver`), `zram-tools` (compressed zram swap tuned for 2–4 GB RAM 2008–2015 machines), PipeWire + WirePlumber audio, NetworkManager, BlueZ Bluetooth, and `brightnessctl`.
- **In-app System controls (`Settings → System`):**
  - Top-corner Wi-Fi signal and laptop battery/charging status badge (cleanly hidden on battery-less mini-PCs and HTPCs).
  - Wi-Fi scanner with password show/hide toggle and Forget action.
  - Bluetooth pairing for headphones, speakers, and remotes.
  - Display brightness slider (5% minimum safety floor so a laptop screen can never be turned completely dark) and PipeWire/PulseAudio volume + output selector.
  - Large **Sleep**, **Restart**, and **Shut Down** buttons with confirmation prompts.
  - **Optional Settings PIN lock** to protect **Extensions** and **System** settings behind a dedicated Settings PIN or an existing profile PIN — great for shared living-room TVs, guests, kids, or non-technical family members so nobody accidentally removes extensions or disconnects Wi-Fi.
- **Automatic sleep & quiet daily updates:** Closing a laptop lid suspends automatically, and `nimbus-os-update.timer` quietly applies Debian security updates and new Nimbus `.deb` releases once per day.

---

## 1. Building the Nimbus OS `.iso`

The ISO builder uses Debian 12 (`bookworm`) `live-build` and runs on any Debian/Ubuntu x86_64 Linux machine (or inside a Debian 12 container).

### Prerequisites (Debian / Ubuntu / WSL2)

```bash
sudo apt-get update
sudo apt-get install -y live-build debian-archive-keyring curl jq dpkg-dev
```

*Note:* `build-iso.sh` defaults its staging directory to `/var/tmp` (instead of `/tmp`, which is often mounted `nodev` or size-limited on WSL2 and Linux hosts). Pass `--work-dir <path>` to place it on another Linux filesystem with at least 6 GB free.

### Build using the latest GitHub Release `.deb`

```bash
sudo packaging/nimbus-os/build-iso.sh
```

### Build using a local `.deb` (for custom or pre-release builds)

```bash
sudo packaging/nimbus-os/build-iso.sh \
  --deb target/x86_64-unknown-linux-gnu/release/bundle/deb/Nimbus_0.5.0_amd64.deb
```

When complete, the bootable hybrid ISO (BIOS + UEFI) and its SHA-256 checksum are written to:

```text
dist/nimbus-os/Nimbus-OS-<version>-amd64.iso
dist/nimbus-os/Nimbus-OS-<version>-amd64.iso.sha256
```

### Dry-run config validation (no root required)

To verify scripts, package lists, overlay files, and staging configuration without building an ISO:

```bash
packaging/nimbus-os/build-iso.sh --dry-run
```

### Testing in QEMU

You can boot and test the live ISO (or an installed virtual disk) in QEMU before flashing a USB drive:

```bash
qemu-system-x86_64 -m 4096 -smp 4 -cdrom dist/nimbus-os/Nimbus-OS-0.5.0-amd64.iso -device virtio-vga -display gtk
```

Booting after installing to disk with `install-nimbus-os` works out of the box (both UEFI and Legacy BIOS).

---

## 2. Flashing the `.iso` to a USB Drive

You'll need a **4 GB or larger** USB flash drive (all data on the USB stick will be erased).

### Option A: Balena Etcher (Windows, macOS, or Linux — Easiest)

1. Download and open [balenaEtcher](https://etcher.balena.io/).
2. Click **Flash from file** and pick `Nimbus-OS-<version>-amd64.iso`.
3. Click **Select target** and choose your USB flash drive.
4. Click **Flash!** and wait for verification to finish.

### Option B: Rufus (Windows)

1. Download and open [Rufus](https://rufus.ie/).
2. Under **Device**, select your USB flash drive.
3. Click **SELECT** and choose `Nimbus-OS-<version>-amd64.iso`.
4. Leave the partition scheme on **MBR** or **GPT** (the ISO is hybrid BIOS + UEFI).
5. Click **START**. If Rufus asks between *ISO Image mode* and *DD Image mode*, choose **DD Image mode** (recommended for Debian hybrid ISOs).

---

## 3. Installing Nimbus OS onto a Laptop, Mini-PC, or HTPC

1. Plug the flashed USB stick into your spare machine and power it on.
2. Open the **Boot Menu** immediately on startup (commonly `F12` on Dell/Lenovo, `F9` on HP, `Esc` on ASUS, or `F2`/`Del` for BIOS settings).
   - *Tip:* If Secure Boot blocks booting, temporarily disable **Secure Boot** in BIOS/UEFI settings.
3. Select the USB drive from the boot menu.
4. At the Nimbus OS boot screen:
   - Choose **Start Nimbus OS (Live)** to test Wi-Fi, sound, and hardware video decoding without touching the internal drive, **or**
   - Choose **Install Nimbus OS to Internal Disk** to launch the interactive installer immediately.
     *(You can also launch the installer anytime from the Live session by pressing `Ctrl+Alt+F2`, logging in as `nimbus` with password `nimbus`, and running `sudo install-nimbus-os`.)*
5. Follow the on-screen prompts in `install-nimbus-os`:
   - It automatically hides the Live USB drive and lists only internal SSDs/HDDs.
   - Enter the number of the target internal drive.
   - Type `YES` in capital letters to confirm wiping the drive and installing Nimbus OS.
6. When installation completes, remove the USB stick and press **Enter** to reboot. The machine will now boot straight into Nimbus fullscreen every time it is turned on.

---

## 4. Initial Setup & Optional Settings Lock

Once Nimbus OS boots up, configure the box right inside Nimbus:

1. **Connect to Wi-Fi (if not on Ethernet):**
   - Click the **Wi-Fi / Battery badge** in the top-right corner (or open **Settings → System**).
   - Click **Scan Wi-Fi**, select your network, enter the password (use the eye icon to check for typos), and click **Join**.
2. **Pair Bluetooth Headphones, Speakers, or a Remote (Optional):**
   - Put your Bluetooth accessory into pairing mode.
   - In **Settings → System → Bluetooth**, click **Scan Bluetooth**, then click **Pair & connect** next to the device.
   - Under **Display & audio**, select your preferred audio output (HDMI, speakers, or Bluetooth) and set your starting volume and brightness.
3. **Install Extensions & Configure Profiles:**
   - Open **Extensions** from the left rail and install the catalogs/add-ons you use.
   - *(Optional)* Under **Settings → General**, adjust **Interface size** (e.g., `115%` or `125%` for 10-foot TV viewing) or enable **High contrast**.
4. **Enable Optional Settings PIN Lock (Optional):**
   - Great for shared living-room TVs, guests, kids, or non-technical family members so nobody accidentally removes extensions or disconnects Wi-Fi.
   - Open **Settings → System → Settings PIN lock**.
   - Choose **Dedicated Settings PIN** (enter a 4–8 digit PIN) **or** choose **Existing profile PIN** if you already set a PIN on a profile under **Settings → General → Profiles**.
   - Click **Save PIN lock**, then click **Lock now**.
   - From this point on, **Extensions** and **Settings → System** require the PIN, while everyone can browse and watch freely.

---

## 5. Automatic Updates & Maintenance

- **Daily silent updates:** Installed systems enable `nimbus-os-update.timer`, which runs once per day around 04:00 (with randomized jitter and `Persistent=true` so machines that were turned off overnight catch up cleanly).
- It applies Debian security updates (`unattended-upgrades`) and checks GitHub Releases for newer `Nimbus_*_amd64.deb` packages, verifying each `.deb` against its `.deb.sig` minisign release signature before installing.
- You can also trigger an update manually from a recovery TTY (`Ctrl+Alt+F2`) with:

```bash
sudo /usr/local/sbin/nimbus-os-update
```

## Troubleshooting

- **Recovery terminal:** Press `Ctrl+Alt+F2` to switch to a text console (login `nimbus`, password `nimbus`), and `Ctrl+Alt+F1` to return to Nimbus. Passwordless autologin is restricted to TTY1 only.
- **Session log:** Kiosk launch and restart logs are stored in `/home/nimbus/.local/share/nimbus/kiosk-session.log`.
- **Testing Appliance Mode on a normal desktop:** Run Nimbus with `NIMBUS_KIOSK=1`, or toggle **Settings → General → Appliance mode (Kiosk)** to preview the status badge and System settings tab without rebooting into Nimbus OS.
