#!/usr/bin/env bash
# Debian 12 (bookworm) live-build ISO builder for Nimbus OS (x86_64).
# Produces: Nimbus-OS-<version>-amd64.iso (hybrid BIOS + UEFI bootable live/installable image).
#
# Usage:
#   sudo packaging/nimbus-os/build-iso.sh --deb path/to/Nimbus_0.4.4_amd64.deb
#   sudo packaging/nimbus-os/build-iso.sh                     # fetches latest .deb from GitHub Releases
#   packaging/nimbus-os/build-iso.sh --dry-run                # validates config and staged tree (no root needed)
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
DRY_RUN=0

usage() {
    cat <<'EOF'
Usage: build-iso.sh [options]

Build a bootable x86_64 Nimbus OS appliance ISO (Debian 12 bookworm + live-build).

Options:
  --deb <path>          Use a local Nimbus_*_amd64.deb instead of downloading from GitHub.
  --repo <owner/repo>   GitHub repository for release downloads (default: nrpeeee/nimbus).
  --release-tag <tag>   GitHub release tag or 'latest' (default: latest).
  --version <version>   Override ISO version label (default: from .deb or version.json).
  --out-dir <dir>       Output directory for the .iso and .sha256 (default: dist/nimbus-os).
  --work-dir <dir>      Working directory for live-build (default: /var/tmp/nimbus-os-build.XXXXXX).
  --mirror <url>        Debian bookworm mirror (default: https://deb.debian.org/debian).
  --dry-run             Validate scripts, overlay, package lists, and stage config without running lb build.
  -h, --help            Show this help text.
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --deb)
            DEB_PATH="${2:-}"
            shift 2
            ;;
        --repo)
            REPO="${2:-}"
            shift 2
            ;;
        --release-tag)
            RELEASE_TAG="${2:-}"
            shift 2
            ;;
        --version)
            VERSION="${2:-}"
            shift 2
            ;;
        --out-dir)
            OUT_DIR="${2:-}"
            shift 2
            ;;
        --work-dir)
            WORK_DIR="${2:-}"
            shift 2
            ;;
        --mirror)
            MIRROR="${2:-}"
            shift 2
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

fail() {
    printf 'ERROR: %s\n' "$*" >&2
    exit 1
}

log() {
    printf '[nimbus-os-build] %s\n' "$*"
}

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

    [[ -f "$pkg_list" ]] || fail "Missing package list: ${pkg_list}"
    [[ -f "$hook" ]] || fail "Missing chroot hook: ${hook}"
    [[ -d "$overlay" ]] || fail "Missing overlay directory: ${overlay}"

    # Verify essential appliance packages are declared.
    local required_pkgs=(
        linux-image-amd64
        firmware-amd-graphics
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
        minisign
    )
    for pkg in "${required_pkgs[@]}"; do
        grep -qx "$pkg" "$pkg_list" || fail "Package list is missing required package: ${pkg}"
    done

    # Verify required overlay files exist.
    local required_files=(
        "etc/default/zramswap"
        "etc/nimbus-os/release-signing.pub"
        "etc/polkit-1/rules.d/50-nimbus-kiosk.rules"
        "etc/udev/rules.d/90-nimbus-backlight.rules"
        "etc/systemd/logind.conf.d/50-nimbus-os.conf"
        "etc/systemd/system/getty@tty1.service.d/zz-nimbus-autologin.conf"
        "etc/systemd/system/nimbus-os-update.service"
        "etc/systemd/system/nimbus-os-update.timer"
        "etc/skel/.bash_profile"
        "lib/live/config/9990-nimbus-autologin"
        "usr/local/bin/nimbus-kiosk-session"
        "usr/local/sbin/install-nimbus-os"
        "usr/local/sbin/nimbus-os-update"
        "usr/share/plymouth/themes/nimbus-os/logo.png"
        "usr/share/plymouth/themes/nimbus-os/nimbus-os.plymouth"
        "usr/share/plymouth/themes/nimbus-os/nimbus-os.script"
    )
    for rel in "${required_files[@]}"; do
        [[ -f "${overlay}/${rel}" ]] || fail "Missing overlay file: ${overlay}/${rel}"
    done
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
    local json
    json="$(curl -fsSL --retry 3 -H 'Accept: application/vnd.github+json' "$api_url")"
    local tag_name deb_url deb_name
    tag_name="$(jq -r '.tag_name // empty' <<< "$json")"
    deb_url="$(jq -r '.assets[] | select(.name | test("_amd64\\.deb$")) | .browser_download_url' <<< "$json" | head -n 1)"
    deb_name="$(jq -r '.assets[] | select(.name | test("_amd64\\.deb$")) | .name' <<< "$json" | head -n 1)"

    [[ -n "$deb_url" ]] || fail "No amd64 .deb asset found in release ${tag_name:-$RELEASE_TAG} of ${REPO}"

    local out_file="${dest_dir}/${deb_name}"
    log "Downloading ${deb_name}..." >&2
    curl -fsSL --retry 3 -o "$out_file" "$deb_url"
    printf '%s\n' "$out_file"
}

validate_source_tree

CREATED_TMP=0
if [[ -z "$WORK_DIR" ]]; then
    # Use /var/tmp instead of /tmp: /tmp on WSL2 and many Linux setups is mounted nodev or size-limited,
    # which breaks /dev/null creation and gpgv inside the debootstrap/live-build chroot.
    WORK_DIR="$(mktemp -d /var/tmp/nimbus-os-build.XXXXXX)"
    CREATED_TMP=1
else
    mkdir -p "$WORK_DIR"
fi

cleanup() {
    if [[ "$CREATED_TMP" == "1" && -d "$WORK_DIR" ]]; then
        if command -v findmnt >/dev/null 2>&1; then
            if findmnt -R -n -o TARGET "$WORK_DIR" >/dev/null 2>&1; then
                printf 'WARNING: Refusing to delete %s because active mount(s) remain underneath it.\n' "$WORK_DIR" >&2
                findmnt -R -n -o TARGET "$WORK_DIR" >&2 || true
                return 0
            fi
        else
            local real_work
            real_work="$(readlink -f "$WORK_DIR" 2>/dev/null || printf '%s' "$WORK_DIR")"
            if [[ -r /proc/mounts ]] && awk -v p="$real_work" '$2 == p || index($2, p "/") == 1 { found=1; exit } END { exit !found }' /proc/mounts; then
                printf 'WARNING: Refusing to delete %s because active mount(s) remain underneath it.\n' "$WORK_DIR" >&2
                return 0
            fi
        fi
        rm -rf --one-file-system "$WORK_DIR"
    fi
}
trap cleanup EXIT

if [[ "$DRY_RUN" != "1" && "${EUID:-$(id -u)}" -ne 0 ]]; then
    fail "Building the ISO requires root (run with sudo, or pass --dry-run to validate config)."
fi

if [[ -z "$DEB_PATH" && "$DRY_RUN" == "0" ]]; then
    mkdir -p "${WORK_DIR}/download"
    DEB_PATH="$(fetch_release_deb "${WORK_DIR}/download")"
fi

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

ISO_NAME="Nimbus-OS-${VERSION}-amd64.iso"

# Stage live-build config tree inside WORK_DIR.
# Clear any stale staged .deb packages and earlier .iso outputs when reusing --work-dir.
STAGE_CFG="${WORK_DIR}/config"
rm -rf "${STAGE_CFG}/includes.chroot/tmp/nimbus-debs"
rm -f "${WORK_DIR}"/*.iso
mkdir -p \
    "${STAGE_CFG}/package-lists" \
    "${STAGE_CFG}/hooks/normal" \
    "${STAGE_CFG}/includes.chroot" \
    "${STAGE_CFG}/includes.chroot/tmp/nimbus-debs" \
    "${STAGE_CFG}/bootloaders/grub-pc" \
    "${STAGE_CFG}/bootloaders/grub-efi"

cp "${SCRIPT_DIR}/config/package-lists/nimbus-os.list.chroot" "${STAGE_CFG}/package-lists/nimbus-os.list.chroot"
cp "${SCRIPT_DIR}/config/hooks/0100-nimbus-os-setup.hook.chroot" "${STAGE_CFG}/hooks/normal/0100-nimbus-os-setup.hook.chroot"
chmod 0755 "${STAGE_CFG}/hooks/normal/0100-nimbus-os-setup.hook.chroot"
cp -a "${SCRIPT_DIR}/overlay/." "${STAGE_CFG}/includes.chroot/"

# Configure clean GRUB live boot menu with dynamic kernel/initrd resolution for both BIOS and UEFI.
# Debian live-build writes versioned filenames (/live/vmlinuz-6.1.0-*-amd64 and
# /live/initrd.img-6.1.0-*-amd64), so use GRUB's regexp globbing with unversioned fallbacks.
# Omit "quiet splash" so boot/session errors are never hidden behind a stuck splash screen.
sed "s|@VERSION@|${VERSION}|g" <<'EOF' > "${STAGE_CFG}/bootloaders/grub-pc/grub.cfg"
set default=0
set timeout=5
set color_normal=light-gray/black
set color_highlight=white/dark-gray

insmod regexp

set live_kernel=""
set live_initrd=""

if [ -e /live/vmlinuz ]; then
    set live_kernel="/live/vmlinuz"
else
    for f in /live/vmlinuz-*; do
        if [ -e "$f" ]; then
            set live_kernel="$f"
        fi
    done
fi

if [ -e /live/initrd.img ]; then
    set live_initrd="/live/initrd.img"
else
    for f in /live/initrd.img-*; do
        if [ -e "$f" ]; then
            set live_initrd="$f"
        fi
    done
fi

menuentry "Start Nimbus OS @VERSION@ (Live)" {
    linux ${live_kernel} boot=live components live-config.username=nimbus live-config.noroot loglevel=3
    initrd ${live_initrd}
}

menuentry "Install Nimbus OS @VERSION@ to Internal Disk" {
    linux ${live_kernel} boot=live components live-config.username=nimbus live-config.noroot nimbus.install=1 loglevel=3
    initrd ${live_initrd}
}
EOF
cp "${STAGE_CFG}/bootloaders/grub-pc/grub.cfg" "${STAGE_CFG}/bootloaders/grub-efi/grub.cfg"

DEBOOTSTRAP_OPTS="--include=gpgv,debian-archive-keyring"
if [[ -f /usr/share/keyrings/debian-archive-keyring.gpg ]]; then
    DEBOOTSTRAP_OPTS="${DEBOOTSTRAP_OPTS} --keyring /usr/share/keyrings/debian-archive-keyring.gpg"
fi

LB_CONFIG_ARGS=(
    --mode debian
    --distribution bookworm
    --architectures amd64
    --archive-areas "main contrib non-free non-free-firmware"
    --mirror-bootstrap "$MIRROR"
    --mirror-chroot "$MIRROR"
    --mirror-binary "$MIRROR"
    --debootstrap-options "$DEBOOTSTRAP_OPTS"
    --debian-installer none
    --bootloaders "grub-pc,grub-efi"
    --binary-images iso-hybrid
    --iso-application "Nimbus OS ${VERSION}"
    --iso-publisher "Nimbus"
    --iso-volume "NIMBUS_OS"
    --bootappend-live "boot=live components live-config.username=nimbus live-config.noroot loglevel=3"
    --apt-recommends false
    --firmware-chroot true
    --security true
    --updates true
)

verify_built_iso() {
    local iso_path="$1"
    local iso_list=""
    local grub_cfg=""

    log "Verifying kernel, initrd, and boot/grub/grub.cfg inside $(basename "$iso_path")..."

    if command -v isoinfo >/dev/null 2>&1; then
        iso_list="$(isoinfo -J -R -f -i "$iso_path" 2>/dev/null || isoinfo -R -f -i "$iso_path")"
        grub_cfg="$(isoinfo -J -R -x /boot/grub/grub.cfg -i "$iso_path" 2>/dev/null || isoinfo -R -x /boot/grub/grub.cfg -i "$iso_path" 2>/dev/null || true)"
    elif command -v bsdtar >/dev/null 2>&1; then
        iso_list="$(bsdtar -tf "$iso_path" | sed 's|^/*|/|')"
        grub_cfg="$(bsdtar -xOf "$iso_path" boot/grub/grub.cfg 2>/dev/null || true)"
    elif command -v xorriso >/dev/null 2>&1; then
        iso_list="$(xorriso -indev "$iso_path" -find / -maxdepth 3 2>/dev/null | sed -n "s|^'\(/.*\)'\$|\1|p")"
        local tmp_grub="${WORK_DIR}/verify-grub.cfg"
        rm -f "$tmp_grub"
        xorriso -osirrox on -indev "$iso_path" -extract /boot/grub/grub.cfg "$tmp_grub" >/dev/null 2>&1 || true
        if [[ -f "$tmp_grub" ]]; then
            grub_cfg="$(cat "$tmp_grub")"
            rm -f "$tmp_grub"
        fi
    else
        fail "Cannot verify built ISO: install isoinfo, bsdtar, or xorriso"
    fi

    [[ -n "$grub_cfg" ]] || fail "Built ISO is missing /boot/grub/grub.cfg"
    grep -qx '/live/filesystem.squashfs' <<< "$iso_list" || fail "Built ISO is missing /live/filesystem.squashfs"

    local kernels initrds
    kernels="$(grep -E '^/live/vmlinuz(-.*)?$' <<< "$iso_list" || true)"
    initrds="$(grep -E '^/live/initrd\.img(-.*)?$' <<< "$iso_list" || true)"
    [[ -n "$kernels" ]] || fail "Built ISO has no kernel image matching /live/vmlinuz* in /live/"
    [[ -n "$initrds" ]] || fail "Built ISO has no initrd image matching /live/initrd.img* in /live/"

    # Verify any literal /live/* paths referenced on linux/initrd lines in grub.cfg exist in the ISO.
    local ref
    while IFS= read -r ref; do
        [[ -n "$ref" ]] || continue
        if [[ "$ref" == *'$'* || "$ref" == *'*'* ]]; then
            continue
        fi
        grep -qx "$ref" <<< "$iso_list" || fail "boot/grub/grub.cfg references missing ISO path: ${ref}"
    done < <(awk '$1 == "linux" || $1 == "initrd" { print $2 }' <<< "$grub_cfg")

    # If grub.cfg uses dynamic wildcard resolution, confirm insmod regexp is present.
    if grep -q '/live/vmlinuz-\*' <<< "$grub_cfg" || grep -q '/live/initrd\.img-\*' <<< "$grub_cfg"; then
        grep -q 'insmod regexp' <<< "$grub_cfg" || fail "boot/grub/grub.cfg uses wildcards without 'insmod regexp'"
    fi

    log "Verified ISO boot files: kernel=$(head -n 1 <<< "$kernels"), initrd=$(head -n 1 <<< "$initrds")"
}

if [[ "$DRY_RUN" == "1" ]]; then
    for bootloader in grub-pc grub-efi; do
        cfg="${STAGE_CFG}/bootloaders/${bootloader}/grub.cfg"
        [[ -f "$cfg" ]] || fail "Missing staged ${bootloader} config: ${cfg}"
        grep -q 'insmod regexp' "$cfg" || fail "Staged ${bootloader}/grub.cfg is missing 'insmod regexp'"
        grep -q '/live/vmlinuz-\*' "$cfg" || fail "Staged ${bootloader}/grub.cfg is missing /live/vmlinuz-* resolution"
        grep -q '/live/initrd\.img-\*' "$cfg" || fail "Staged ${bootloader}/grub.cfg is missing /live/initrd.img-* resolution"
        grep -q 'live-config\.username=nimbus' "$cfg" || fail "Staged ${bootloader}/grub.cfg is missing live-config.username=nimbus"
        grep -q 'live-config\.noroot' "$cfg" || fail "Staged ${bootloader}/grub.cfg is missing live-config.noroot"
        if grep -q 'quiet splash' "$cfg"; then
            fail "Staged ${bootloader}/grub.cfg must not hide boot errors behind 'quiet splash'"
        fi
    done
    log "Dry-run validation succeeded!"
    log "Target ISO: ${OUT_DIR}/${ISO_NAME}"
    log "Staged config directory: ${STAGE_CFG}"
    log "Package count: $(grep -Evc '^[[:space:]]*(#|$)' "${STAGE_CFG}/package-lists/nimbus-os.list.chroot")"
    log "lb config arguments: ${LB_CONFIG_ARGS[*]}"
    exit 0
fi

command -v lb >/dev/null 2>&1 || fail "Debian live-build ('lb') is required. Install with: sudo apt-get install live-build"

[[ -n "$DEB_PATH" && -f "$DEB_PATH" ]] || fail "Specified .deb not found: ${DEB_PATH:-<unset>}"
if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --info "$DEB_PATH" >/dev/null || fail "Invalid .deb package: ${DEB_PATH}"
fi
cp "$DEB_PATH" "${STAGE_CFG}/includes.chroot/tmp/nimbus-debs/"
log "Staged package: $(basename "$DEB_PATH")"

log "Configuring live-build for Debian 12 (bookworm) amd64..."
pushd "$WORK_DIR" >/dev/null
lb config "${LB_CONFIG_ARGS[@]}"

log "Building ${ISO_NAME} (this typically takes 10-20 minutes)..."
lb build
popd >/dev/null

BUILT_ISO="$(find "$WORK_DIR" -maxdepth 1 -type f -name '*.iso' | head -n 1)"
[[ -n "$BUILT_ISO" && -f "$BUILT_ISO" ]] || fail "live-build finished but no .iso image was produced in ${WORK_DIR}"

verify_built_iso "$BUILT_ISO"

mkdir -p "$OUT_DIR"
FINAL_ISO="${OUT_DIR}/${ISO_NAME}"
mv -f "$BUILT_ISO" "$FINAL_ISO"
(
    cd "$OUT_DIR"
    sha256sum "$ISO_NAME" > "${ISO_NAME}.sha256"
)

log "Built bootable ISO: ${FINAL_ISO}"
log "SHA-256 checksum:   ${FINAL_ISO}.sha256"
