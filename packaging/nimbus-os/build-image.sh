#!/usr/bin/env bash
# Debian 13 (trixie) A/B image + signed RAUC bundle builder for Nimbus OS (x86_64).
# Produces:
#   - Nimbus-OS-<version>-amd64.raucb  (signed RAUC A/B rootfs bundle)
#   - Nimbus-OS-<version>-amd64.img    (hybrid Legacy BIOS + UEFI GPT disk image with A/B + /data)
#   - Nimbus-OS-<version>-amd64.img.sha256
#
# Usage:
#   sudo packaging/nimbus-os/build-image.sh --deb path/to/Nimbus_0.5.0_amd64.deb --dev-certs
#   sudo packaging/nimbus-os/build-image.sh --deb path/to/Nimbus.deb --slot-size-gib 6 --cert ... --key ... --keyring ...
#   packaging/nimbus-os/build-image.sh --dry-run
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

DEB_PATH=""
REPO="nrpeeee/nimbus"
RELEASE_TAG="latest"
VERSION=""
OUT_DIR="${REPO_ROOT}/dist/nimbus-os"
WORK_DIR=""
MIRROR="https://deb.debian.org/debian"
SUITE="trixie"
SLOT_SIZE_MIB="${NIMBUS_SLOT_SIZE_MIB:-}"
SLOT_SIZE_GIB="${NIMBUS_SLOT_SIZE_GIB:-4}"
DATA_SIZE_MIB="${NIMBUS_DATA_SIZE_MIB:-2048}"
RAUC_CERT="${NIMBUS_RAUC_CERT:-}"
RAUC_KEY="${NIMBUS_RAUC_KEY:-}"
RAUC_KEYRING="${NIMBUS_RAUC_KEYRING:-}"
USE_DEV_CERTS=0
BUNDLE_ONLY=0
FORCE_HEALTH_FAIL=0
HEADLESS_TEST=0
DRY_RUN=0

usage() {
    cat <<'EOF'
Usage: build-image.sh [options]

Build a Debian 13 (trixie) read-only A/B Nimbus OS disk image and signed RAUC bundle (.raucb).

Options:
  --deb <path>            Local Nimbus_*_amd64.deb (downloads latest GitHub Release if omitted).
  --repo <owner/repo>     GitHub repository for release downloads (default: nrpeeee/nimbus).
  --release-tag <tag>     GitHub release tag or 'latest' (default: latest).
  --version <version>     Override OS image version label (default: from .deb or version.json).
  --slot-size-gib <GiB>   Size of each A/B root slot in GiB (default: 4; env: NIMBUS_SLOT_SIZE_GIB).
  --slot-size-mib <MiB>   Size of each A/B root slot in MiB (overrides --slot-size-gib; env: NIMBUS_SLOT_SIZE_MIB).
  --data-size-mib <MiB>   Initial /data partition size in raw disk image in MiB (default: 2048).
  --cert <path>           RAUC bundle signing certificate PEM (env: NIMBUS_RAUC_CERT).
  --key <path>            RAUC bundle signing private key PEM (env: NIMBUS_RAUC_KEY).
  --keyring <path>        RAUC CA keyring PEM embedded at /etc/rauc/ca.cert.pem (env: NIMBUS_RAUC_KEYRING).
  --dev-certs             Auto-generate/reuse local self-signed dev RAUC certs in <out-dir>/dev-certs.
  --bundle-only           Build only the rootfs ext4 and signed .raucb bundle (skip raw .img).
  --force-health-fail     Bake /etc/nimbus-os/force-health-fail into the rootfs (for rollback testing).
  --headless-test         Append nimbus.headless_test=1 to GRUB cmdline (for headless QEMU testing).
  --out-dir <dir>         Output directory (default: dist/nimbus-os).
  --work-dir <dir>        Working directory (default: /var/tmp/nimbus-os-ab.XXXXXX).
  --mirror <url>          Debian trixie mirror (default: https://deb.debian.org/debian).
  --dry-run               Validate configs, scripts, and partition geometry without building.
  -h, --help              Show this help text.
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --deb) DEB_PATH="${2:-}"; shift 2 ;;
        --repo) REPO="${2:-}"; shift 2 ;;
        --release-tag) RELEASE_TAG="${2:-}"; shift 2 ;;
        --version) VERSION="${2:-}"; shift 2 ;;
        --slot-size-gib) SLOT_SIZE_GIB="${2:-}"; SLOT_SIZE_MIB=""; shift 2 ;;
        --slot-size-mib) SLOT_SIZE_MIB="${2:-}"; shift 2 ;;
        --data-size-mib) DATA_SIZE_MIB="${2:-}"; shift 2 ;;
        --cert) RAUC_CERT="${2:-}"; shift 2 ;;
        --key) RAUC_KEY="${2:-}"; shift 2 ;;
        --keyring) RAUC_KEYRING="${2:-}"; shift 2 ;;
        --dev-certs) USE_DEV_CERTS=1; shift ;;
        --bundle-only) BUNDLE_ONLY=1; shift ;;
        --force-health-fail) FORCE_HEALTH_FAIL=1; shift ;;
        --headless-test) HEADLESS_TEST=1; shift ;;
        --out-dir) OUT_DIR="${2:-}"; shift 2 ;;
        --work-dir) WORK_DIR="${2:-}"; shift 2 ;;
        --mirror) MIRROR="${2:-}"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done

fail() {
    printf 'ERROR: %s\n' "$*" >&2
    exit 1
}

log() {
    printf '[nimbus-os-build] %s\n' "$*"
}

# Resolve slot size in MiB (default: 4 GiB = 4096 MiB).
if [[ -z "$SLOT_SIZE_MIB" ]]; then
    if ! [[ "$SLOT_SIZE_GIB" =~ ^[0-9]+$ ]] || (( SLOT_SIZE_GIB < 2 )); then
        fail "Invalid --slot-size-gib: ${SLOT_SIZE_GIB} (must be integer >= 2)"
    fi
    SLOT_SIZE_MIB=$((SLOT_SIZE_GIB * 1024))
else
    if ! [[ "$SLOT_SIZE_MIB" =~ ^[0-9]+$ ]] || (( SLOT_SIZE_MIB < 2048 )); then
        fail "Invalid --slot-size-mib: ${SLOT_SIZE_MIB} (must be integer >= 2048)"
    fi
fi
if ! [[ "$DATA_SIZE_MIB" =~ ^[0-9]+$ ]] || (( DATA_SIZE_MIB < 512 )); then
    fail "Invalid --data-size-mib: ${DATA_SIZE_MIB} (must be integer >= 512)"
fi

# GPT partition offsets (MiB, 1 MiB aligned)
BIOS_START=1
BIOS_END=3
EFI_START=3
EFI_END=515
ROOT_A_START=515
ROOT_A_END=$((ROOT_A_START + SLOT_SIZE_MIB))
ROOT_B_START=$ROOT_A_END
ROOT_B_END=$((ROOT_B_START + SLOT_SIZE_MIB))
DATA_START=$ROOT_B_END
DISK_TOTAL_MIB=$((DATA_START + DATA_SIZE_MIB + 16))

read_repo_version() {
    if [[ -f "${REPO_ROOT}/version.json" ]]; then
        if command -v jq >/dev/null 2>&1; then
            jq -r '.version // empty' "${REPO_ROOT}/version.json"
            return 0
        fi
        sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "${REPO_ROOT}/version.json" | head -n 1
    fi
}

validate_source_tree() {
    local pkg_list="${SCRIPT_DIR}/config/package-lists/nimbus-os.list.chroot"
    local hook="${SCRIPT_DIR}/config/hooks/0100-nimbus-os-setup.hook.chroot"
    local overlay="${SCRIPT_DIR}/overlay"
    local grub_cfg="${SCRIPT_DIR}/grub/grub.cfg"
    local efi_stub="${SCRIPT_DIR}/grub/efi-stub-grub.cfg"
    local rauc_conf="${overlay}/etc/rauc/system.conf"

    [[ -f "$pkg_list" ]] || fail "Missing package list: ${pkg_list}"
    [[ -f "$hook" ]] || fail "Missing chroot hook: ${hook}"
    [[ -d "$overlay" ]] || fail "Missing overlay directory: ${overlay}"
    [[ -f "$grub_cfg" ]] || fail "Missing GRUB A/B config: ${grub_cfg}"
    [[ -f "$efi_stub" ]] || fail "Missing UEFI stub GRUB config: ${efi_stub}"
    [[ -f "$rauc_conf" ]] || fail "Missing RAUC system.conf: ${rauc_conf}"

    # Verify essential Debian 13 (trixie) + RAUC A/B packages are declared.
    local required_pkgs=(
        linux-image-amd64
        rauc
        firmware-amd-graphics
        firmware-intel-graphics
        firmware-mediatek
        firmware-iwlwifi
        firmware-realtek
        firmware-brcm80211
        firmware-atheros
        mesa-va-drivers
        intel-media-va-driver
        i965-va-driver
        zram-tools
        pipewire
        pipewire-pulse
        wireplumber
        network-manager
        bluez
        brightnessctl
        plymouth
        cage
        libmpv2
        libgtk-3-0t64
        grub2-common
        grub-pc-bin
        grub-efi-amd64-bin
    )
    for pkg in "${required_pkgs[@]}"; do
        grep -qx "$pkg" "$pkg_list" || fail "Package list is missing required package: ${pkg}"
    done

    # Ensure legacy in-place apt/live-boot packages are NOT included in the A/B image.
    local forbidden_pkgs=(
        unattended-upgrades
        live-boot
        live-config
        live-config-systemd
    )
    for pkg in "${forbidden_pkgs[@]}"; do
        if grep -qx "$pkg" "$pkg_list"; then
            fail "Package list must not include ${pkg} in the read-only A/B image"
        fi
    done

    # Verify required overlay files exist.
    local required_files=(
        "etc/dbus-1/system.d/50-nimbus-rauc-readonly.conf"
        "etc/default/zramswap"
        "etc/fstab"
        "etc/nimbus-os/release-signing.pub"
        "etc/polkit-1/rules.d/50-nimbus-kiosk.rules"
        "etc/rauc/system.conf"
        "etc/skel/.bash_profile"
        "etc/systemd/journald.conf.d/50-nimbus-os.conf"
        "etc/systemd/logind.conf.d/50-nimbus-os.conf"
        "etc/systemd/system/getty@tty1.service.d/zz-nimbus-autologin.conf"
        "etc/systemd/system/nimbus-data-init.service"
        "etc/systemd/system/nimbus-boot-health.service"
        "etc/systemd/system/nimbus-rauc-update.service"
        "etc/systemd/system/nimbus-rauc-update.timer"
        "etc/udev/rules.d/90-nimbus-backlight.rules"
        "usr/local/bin/nimbus-kiosk-session"
        "usr/local/sbin/install-nimbus-os"
        "usr/local/sbin/nimbus-data-init"
        "usr/local/sbin/nimbus-boot-health"
        "usr/local/sbin/nimbus-rauc-update"
        "usr/share/plymouth/themes/nimbus-os/logo.png"
        "usr/share/plymouth/themes/nimbus-os/nimbus-os.plymouth"
        "usr/share/plymouth/themes/nimbus-os/nimbus-os.script"
    )
    for rel in "${required_files[@]}"; do
        [[ -f "${overlay}/${rel}" ]] || fail "Missing overlay file: ${overlay}/${rel}"
    done

    # Validate RAUC + GRUB grubenv path contract.
    grep -qx 'bootloader=grub' "$rauc_conf" || fail "RAUC system.conf must set bootloader=grub"
    grep -qx 'grubenv=/boot/efi/grub/grubenv' "$rauc_conf" || fail "RAUC system.conf must point grubenv to /boot/efi/grub/grubenv"
    grep -Fq 'search --no-floppy --label --set=esp NIMBUS_EFI' "$grub_cfg" || fail "grub.cfg must resolve shared ESP NIMBUS_EFI"
    # shellcheck disable=SC2016
    grep -Fq 'set prefix="($esp)/grub"' "$grub_cfg" || fail 'grub.cfg must pin $prefix to ($esp)/grub'
    # shellcheck disable=SC2016
    grep -Fq 'load_env -f "$prefix/grubenv"' "$grub_cfg" || fail 'grub.cfg must load $prefix/grubenv'
    # shellcheck disable=SC2016
    grep -Fq 'save_env -f "$prefix/grubenv"' "$grub_cfg" || fail 'grub.cfg must save tries to $prefix/grubenv'
    # shellcheck disable=SC2016
    grep -Fq 'configfile "$prefix/grub.cfg"' "$efi_stub" || fail 'efi-stub-grub.cfg must chainload $prefix/grub.cfg'
}

fetch_release_deb() {
    local dest_dir="$1"
    command -v curl >/dev/null 2>&1 || fail "curl is required to fetch Nimbus .deb from GitHub"
    command -v jq >/dev/null 2>&1 || fail "jq is required to parse GitHub Release metadata"

    local api_url
    if [[ "$RELEASE_TAG" == "latest" ]]; then
        api_url="https://api.github.com/repos/${REPO}/releases/latest"
    else
        api_url="https://api.github.com/repos/${REPO}/releases/tags/${RELEASE_TAG}"
    fi

    log "Querying GitHub Releases (${api_url})..." >&2
    local token="${GH_TOKEN:-${GITHUB_TOKEN:-}}"
    local -a curl_headers=(
        -H 'Accept: application/vnd.github+json'
        -H 'X-GitHub-Api-Version: 2022-11-28'
    )
    if [[ -n "$token" ]]; then
        curl_headers+=(-H "Authorization: Bearer ${token}")
    fi

    local json tag_name deb_url deb_api_url deb_name
    if ! json="$(curl -fsSL --retry 3 "${curl_headers[@]}" "$api_url")"; then
        fail "Failed to query GitHub Releases (${api_url}). Set GH_TOKEN/GITHUB_TOKEN to avoid API rate limits, or pass --deb <path>."
    fi
    tag_name="$(jq -r '.tag_name // empty' <<< "$json")"
    deb_url="$(jq -r '.assets[] | select(.name | test("_amd64\\.deb$")) | .browser_download_url' <<< "$json" | head -n 1)"
    deb_api_url="$(jq -r '.assets[] | select(.name | test("_amd64\\.deb$")) | .url' <<< "$json" | head -n 1)"
    deb_name="$(jq -r '.assets[] | select(.name | test("_amd64\\.deb$")) | .name' <<< "$json" | head -n 1)"

    [[ -n "$deb_url" ]] || fail "No amd64 .deb asset found in release ${tag_name:-$RELEASE_TAG} of ${REPO}"

    local out_file="${dest_dir}/${deb_name}"
    log "Downloading ${deb_name}..." >&2
    if [[ -n "$token" && -n "$deb_api_url" ]]; then
        if ! curl -fsSL --retry 3 \
            -H 'Accept: application/octet-stream' \
            -H 'X-GitHub-Api-Version: 2022-11-28' \
            -H "Authorization: Bearer ${token}" \
            -o "$out_file" "$deb_api_url"; then
            fail "Failed to download ${deb_name} from ${deb_api_url}"
        fi
    else
        if ! curl -fsSL --retry 3 -o "$out_file" "$deb_url"; then
            fail "Failed to download ${deb_name} from ${deb_url}"
        fi
    fi
    printf '%s\n' "$out_file"
}

validate_source_tree

if [[ -z "$VERSION" ]]; then
    if [[ -n "$DEB_PATH" && -f "$DEB_PATH" ]]; then
        if command -v dpkg-deb >/dev/null 2>&1; then
            VERSION="$(dpkg-deb -f "$DEB_PATH" Version 2>/dev/null || true)"
        fi
        if [[ -z "$VERSION" ]]; then
            deb_base="$(basename "$DEB_PATH")"
            if [[ "$deb_base" =~ _([0-9][^_]*)_amd64\.deb$ ]]; then
                VERSION="${BASH_REMATCH[1]}"
            fi
        fi
    fi
fi
if [[ -z "$VERSION" ]]; then
    VERSION="$(read_repo_version)"
fi
VERSION="${VERSION:-0.0.0}"

BUNDLE_NAME="Nimbus-OS-${VERSION}-amd64.raucb"
IMG_NAME="Nimbus-OS-${VERSION}-amd64.img"

if [[ "$DRY_RUN" == "1" ]]; then
    log "Dry-run validation succeeded!"
    log "Distribution:      Debian 13 (${SUITE}) amd64"
    log "Target bundle:     ${OUT_DIR}/${BUNDLE_NAME}"
    log "Target disk image: ${OUT_DIR}/${IMG_NAME}"
    log "Slot size:         ${SLOT_SIZE_MIB} MiB each (rootfs_a: ${ROOT_A_START}-${ROOT_A_END} MiB, rootfs_b: ${ROOT_B_START}-${ROOT_B_END} MiB)"
    log "Data partition:    ${DATA_SIZE_MIB} MiB initial (total raw image: ${DISK_TOTAL_MIB} MiB)"
    log "Package count:     $(grep -Evc '^[[:space:]]*(#|$)' "${SCRIPT_DIR}/config/package-lists/nimbus-os.list.chroot")"
    exit 0
fi

if [[ "${EUID:-$(id -u)}" -ne 0 ]]; then
    fail "Building the A/B image requires root (run with sudo, or pass --dry-run to validate config)."
fi

for cmd in mmdebstrap rauc mke2fs mkfs.vfat parted losetup grub-install grub-editenv; do
    command -v "$cmd" >/dev/null 2>&1 || fail "Missing required build tool: ${cmd}"
done

CREATED_TMP=0
if [[ -z "$WORK_DIR" ]]; then
    WORK_DIR="$(mktemp -d /var/tmp/nimbus-os-ab.XXXXXX)"
    CREATED_TMP=1
else
    mkdir -p "$WORK_DIR"
fi

LOOP_DEV=""
ESP_MNT="${WORK_DIR}/mnt-esp"
DATA_MNT="${WORK_DIR}/mnt-data"

cleanup() {
    set +e
    for mp in "$ESP_MNT" "$DATA_MNT"; do
        if mountpoint -q "$mp" 2>/dev/null; then
            umount -lf "$mp" 2>/dev/null || true
        fi
    done
    if [[ -n "$LOOP_DEV" ]]; then
        losetup -d "$LOOP_DEV" 2>/dev/null || true
    fi
    if [[ "$CREATED_TMP" == "1" && -d "$WORK_DIR" ]]; then
        rm -rf --one-file-system "$WORK_DIR"
    fi
}
trap cleanup EXIT

mkdir -p "$OUT_DIR"

if [[ "$USE_DEV_CERTS" == "1" ]]; then
    DEV_CERT_DIR="${OUT_DIR}/dev-certs"
    bash "${SCRIPT_DIR}/rauc/gen-dev-certs.sh" "$DEV_CERT_DIR"
    RAUC_CERT="${RAUC_CERT:-${DEV_CERT_DIR}/dev.cert.pem}"
    RAUC_KEY="${RAUC_KEY:-${DEV_CERT_DIR}/dev.key.pem}"
    RAUC_KEYRING="${RAUC_KEYRING:-${DEV_CERT_DIR}/ca.cert.pem}"
fi

[[ -n "$RAUC_CERT" && -f "$RAUC_CERT" ]] || fail "RAUC signing cert required (--cert or --dev-certs)"
[[ -n "$RAUC_KEY" && -f "$RAUC_KEY" ]] || fail "RAUC signing key required (--key or --dev-certs)"
[[ -n "$RAUC_KEYRING" && -f "$RAUC_KEYRING" ]] || fail "RAUC CA keyring required (--keyring or --dev-certs)"

if [[ -z "$DEB_PATH" ]]; then
    mkdir -p "${WORK_DIR}/download"
    DEB_PATH="$(fetch_release_deb "${WORK_DIR}/download")"
fi
[[ -f "$DEB_PATH" ]] || fail "Specified .deb not found: ${DEB_PATH}"
dpkg-deb --info "$DEB_PATH" >/dev/null || fail "Invalid .deb package: ${DEB_PATH}"

# 1. Build Debian 13 (trixie) rootfs directory with mmdebstrap.
ROOTFS_DIR="${WORK_DIR}/rootfs"
rm -rf "$ROOTFS_DIR"
mkdir -p "$ROOTFS_DIR"

PKGS="$(grep -Ev '^[[:space:]]*(#|$)' "${SCRIPT_DIR}/config/package-lists/nimbus-os.list.chroot" | paste -sd, -)"

log "Bootstrapping Debian 13 (${SUITE}) rootfs with mmdebstrap..."
mmdebstrap \
    --variant=minbase \
    --arch=amd64 \
    --keyring=/usr/share/keyrings/debian-archive-keyring.gpg \
    --components="main,contrib,non-free,non-free-firmware" \
    --include="$PKGS" \
    --aptopt='APT::Install-Recommends "false"' \
    "$SUITE" \
    "$ROOTFS_DIR" \
    "$MIRROR"

log "Applying Nimbus OS overlay, RAUC keyring, and version metadata..."
cp -a "${SCRIPT_DIR}/overlay/." "${ROOTFS_DIR}/"
# Normalize file modes so WSL/NTFS checkouts never leave systemd units or configs world-writable/executable.
find "${ROOTFS_DIR}/etc/systemd" -type f -exec chmod 0644 {} +
find "${ROOTFS_DIR}/etc/dbus-1" "${ROOTFS_DIR}/etc/polkit-1" "${ROOTFS_DIR}/etc/udev" -type f -exec chmod 0644 {} + 2>/dev/null || true
chmod 0644 "${ROOTFS_DIR}/etc/fstab" "${ROOTFS_DIR}/etc/rauc/system.conf" "${ROOTFS_DIR}/etc/default/zramswap" "${ROOTFS_DIR}/etc/nimbus-os/release-signing.pub" 2>/dev/null || true
find "${ROOTFS_DIR}/usr/local/bin" "${ROOTFS_DIR}/usr/local/sbin" -type f -exec chmod 0755 {} +
install -m 0644 "$RAUC_KEYRING" "${ROOTFS_DIR}/etc/rauc/ca.cert.pem"
mkdir -p "${ROOTFS_DIR}/etc/nimbus-os" "${ROOTFS_DIR}/tmp/nimbus-debs"
printf '%s\n' "$VERSION" > "${ROOTFS_DIR}/etc/nimbus-os/version"
cp "$DEB_PATH" "${ROOTFS_DIR}/tmp/nimbus-debs/"

if [[ "$FORCE_HEALTH_FAIL" == "1" ]]; then
    log "Baking /etc/nimbus-os/force-health-fail marker into rootfs (rollback test build)."
    touch "${ROOTFS_DIR}/etc/nimbus-os/force-health-fail"
fi

cp "${SCRIPT_DIR}/config/hooks/0100-nimbus-os-setup.hook.chroot" "${ROOTFS_DIR}/tmp/0100-nimbus-os-setup.hook.chroot"
chmod 0755 "${ROOTFS_DIR}/tmp/0100-nimbus-os-setup.hook.chroot"
chroot "$ROOTFS_DIR" /tmp/0100-nimbus-os-setup.hook.chroot
rm -f "${ROOTFS_DIR}/tmp/0100-nimbus-os-setup.hook.chroot"

# 2. Pack rootfs into a read-only ext4 image matching the configured slot size.
ROOTFS_EXT4="${WORK_DIR}/rootfs.ext4"
rm -f "$ROOTFS_EXT4"
log "Creating ${SLOT_SIZE_MIB} MiB ext4 rootfs image..."
truncate -s "${SLOT_SIZE_MIB}M" "$ROOTFS_EXT4"
mke2fs -t ext4 -d "$ROOTFS_DIR" -L NIMBUS_ROOT -F "$ROOTFS_EXT4" >/dev/null
e2fsck -pf "$ROOTFS_EXT4" >/dev/null || true

# 3. Create signed RAUC bundle (.raucb).
BUNDLE_STAGE="${WORK_DIR}/bundle-stage"
rm -rf "$BUNDLE_STAGE"
mkdir -p "$BUNDLE_STAGE"
ln -f "$ROOTFS_EXT4" "${BUNDLE_STAGE}/rootfs.ext4"
cat > "${BUNDLE_STAGE}/manifest.raucm" <<EOF
[update]
compatible=nimbus-os-x86_64
version=${VERSION}

[bundle]
format=verity

[image.rootfs]
filename=rootfs.ext4
EOF

OUT_BUNDLE="${OUT_DIR}/${BUNDLE_NAME}"
rm -f "$OUT_BUNDLE"
log "Signing RAUC bundle ${BUNDLE_NAME}..."
rauc bundle \
    --cert="$RAUC_CERT" \
    --key="$RAUC_KEY" \
    "$BUNDLE_STAGE" \
    "$OUT_BUNDLE"

(
    cd "$OUT_DIR"
    sha256sum "$BUNDLE_NAME" > "${BUNDLE_NAME}.sha256"
)
log "Built RAUC bundle: ${OUT_BUNDLE}"

if [[ "$BUNDLE_ONLY" == "1" ]]; then
    exit 0
fi

# 4. Assemble hybrid Legacy BIOS + UEFI GPT raw disk image.
RAW_IMG="${WORK_DIR}/${IMG_NAME}"
rm -f "$RAW_IMG"
log "Creating ${DISK_TOTAL_MIB} MiB hybrid BIOS+UEFI A/B disk image..."
truncate -s "${DISK_TOTAL_MIB}M" "$RAW_IMG"

parted -s "$RAW_IMG" mklabel gpt
parted -s "$RAW_IMG" mkpart bios_grub "${BIOS_START}MiB" "${BIOS_END}MiB"
parted -s "$RAW_IMG" set 1 bios_grub on
parted -s "$RAW_IMG" mkpart NIMBUS_EFI fat32 "${EFI_START}MiB" "${EFI_END}MiB"
parted -s "$RAW_IMG" set 2 esp on
parted -s "$RAW_IMG" mkpart rootfs_a ext4 "${ROOT_A_START}MiB" "${ROOT_A_END}MiB"
parted -s "$RAW_IMG" mkpart rootfs_b ext4 "${ROOT_B_START}MiB" "${ROOT_B_END}MiB"
parted -s "$RAW_IMG" mkpart NIMBUS_DATA ext4 "${DATA_START}MiB" 100%

LOOP_DEV="$(losetup --find --show --partscan "$RAW_IMG")"
udevadm settle 2>/dev/null || sleep 1

EFI_PART="${LOOP_DEV}p2"
ROOT_A_PART="${LOOP_DEV}p3"
ROOT_B_PART="${LOOP_DEV}p4"
DATA_PART="${LOOP_DEV}p5"

mkfs.vfat -F 32 -n NIMBUS_EFI "$EFI_PART" >/dev/null
log "Writing rootfs.ext4 into slot A (${ROOT_A_PART})..."
dd if="$ROOTFS_EXT4" of="$ROOT_A_PART" bs=4M status=none
mkfs.ext4 -F -L NIMBUS_ROOT_B "$ROOT_B_PART" >/dev/null
mkfs.ext4 -F -L NIMBUS_DATA "$DATA_PART" >/dev/null

# Pre-seed /data/rauc directory so RAUC statusfile works cleanly on first boot.
mkdir -p "$DATA_MNT"
mount "$DATA_PART" "$DATA_MNT"
mkdir -p "${DATA_MNT}/rauc"
umount "$DATA_MNT"

# Install both Legacy BIOS (i386-pc) and UEFI (x86_64-efi) GRUB sharing /boot/efi/grub/grubenv.
mkdir -p "$ESP_MNT"
mount "$EFI_PART" "$ESP_MNT"
mkdir -p "${ESP_MNT}/grub" "${ESP_MNT}/EFI/BOOT"

log "Installing GRUB (i386-pc Legacy BIOS + x86_64-efi UEFI) onto shared ESP..."
grub-install \
    --target=i386-pc \
    --boot-directory="$ESP_MNT" \
    --modules="part_gpt fat ext2 search search_label search_fs_uuid regexp loadenv normal boot linux" \
    "$LOOP_DEV"

grub-install \
    --target=x86_64-efi \
    --efi-directory="$ESP_MNT" \
    --boot-directory="$ESP_MNT" \
    --removable \
    --no-nvram \
    --modules="part_gpt fat ext2 search search_label search_fs_uuid regexp loadenv normal boot linux"

cp "${SCRIPT_DIR}/grub/grub.cfg" "${ESP_MNT}/grub/grub.cfg"
if [[ "$HEADLESS_TEST" == "1" ]]; then
    sed -i 's|quiet splash loglevel=3 |loglevel=3 nimbus.headless_test=1 |g' "${ESP_MNT}/grub/grub.cfg"
fi
cp "${SCRIPT_DIR}/grub/efi-stub-grub.cfg" "${ESP_MNT}/EFI/BOOT/grub.cfg"

# Initialize shared RAUC grubenv (Slot A active and good, Slot B inactive).
rm -f "${ESP_MNT}/grub/grubenv"
grub-editenv "${ESP_MNT}/grub/grubenv" create
grub-editenv "${ESP_MNT}/grub/grubenv" set ORDER="A B" A_OK=1 B_OK=0 A_TRY=0 B_TRY=0

sync
umount "$ESP_MNT"
losetup -d "$LOOP_DEV"
LOOP_DEV=""

FINAL_IMG="${OUT_DIR}/${IMG_NAME}"
mv -f "$RAW_IMG" "$FINAL_IMG"
(
    cd "$OUT_DIR"
    sha256sum "$IMG_NAME" > "${IMG_NAME}.sha256"
)

log "Built hybrid BIOS+UEFI A/B disk image: ${FINAL_IMG}"
log "SHA-256 checksum:                      ${FINAL_IMG}.sha256"
