#!/usr/bin/env bash
# QEMU test harness for Nimbus OS Debian 13 A/B (RAUC + GRUB) on both UEFI and Legacy BIOS.
# Launches disposable VM copies of the built raw disk image and optionally serves
# good/bad .raucb test bundles over QEMU user-mode networking (http://10.0.2.2:<port>/).
set -euo pipefail

MODE="both"
IMAGE_PATH=""
GOOD_BUNDLE=""
BAD_BUNDLE=""
OVMF_CODE=""
OVMF_VARS=""
MEMORY_MIB=2048
CPUS=2
HTTP_PORT=18080
AUTO_MODE=0
DRY_RUN=0

usage() {
    cat <<'EOF'
Usage: test-qemu.sh [options]

Boot Nimbus OS A/B disk image in QEMU under UEFI (OVMF) and/or Legacy BIOS (SeaBIOS)
to verify Slot A initial boot, healthy A -> B upgrade, and broken B -> A automatic
fallback back to Slot B.

Options:
  --mode <uefi|bios|both>   Firmware mode to test (default: both).
  --image <path>            Path to Nimbus-OS-*-amd64.img.
  --good-bundle <path>      Optional healthy .raucb bundle (served at http://10.0.2.2:<port>/good.raucb).
  --bad-bundle <path>       Optional broken .raucb bundle (served at http://10.0.2.2:<port>/bad.raucb).
  --ovmf-code <path>        Override OVMF_CODE.fd path.
  --ovmf-vars <path>        Override OVMF_VARS.fd template path.
  --memory <MiB>            VM RAM in MiB (default: 2048).
  --cpus <N>                VM vCPU count (default: 2).
  --port <port>             Host HTTP port for serving test bundles (default: 18080).
  --auto                    Run Phases 1-3 non-interactively via test-qemu-auto.py.
  --dry-run                 Validate options and print QEMU commands + 3-phase checklist without running QEMU.
  -h, --help                Show this help text.
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --mode) MODE="${2:-}"; shift 2 ;;
        --image) IMAGE_PATH="${2:-}"; shift 2 ;;
        --good-bundle) GOOD_BUNDLE="${2:-}"; shift 2 ;;
        --bad-bundle) BAD_BUNDLE="${2:-}"; shift 2 ;;
        --ovmf-code) OVMF_CODE="${2:-}"; shift 2 ;;
        --ovmf-vars) OVMF_VARS="${2:-}"; shift 2 ;;
        --memory) MEMORY_MIB="${2:-}"; shift 2 ;;
        --cpus) CPUS="${2:-}"; shift 2 ;;
        --port) HTTP_PORT="${2:-}"; shift 2 ;;
        --auto) AUTO_MODE=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done

case "$MODE" in
    uefi|bios|both) ;;
    *) echo "ERROR: --mode must be one of: uefi, bios, both" >&2; exit 1 ;;
esac

detect_ovmf() {
    if [[ -z "$OVMF_CODE" ]]; then
        for candidate in \
            /usr/share/OVMF/OVMF_CODE_4M.fd \
            /usr/share/OVMF/OVMF_CODE.fd \
            /usr/share/edk2/x64/OVMF_CODE.4m.fd \
            /usr/share/edk2/ovmf/OVMF_CODE.fd; do
            if [[ -f "$candidate" ]]; then
                OVMF_CODE="$candidate"
                break
            fi
        done
    fi
    if [[ -z "$OVMF_VARS" ]]; then
        for candidate in \
            /usr/share/OVMF/OVMF_VARS_4M.fd \
            /usr/share/OVMF/OVMF_VARS.fd \
            /usr/share/edk2/x64/OVMF_VARS.4m.fd \
            /usr/share/edk2/ovmf/OVMF_VARS.fd; do
            if [[ -f "$candidate" ]]; then
                OVMF_VARS="$candidate"
                break
            fi
        done
    fi
}

print_checklist() {
    local fw="$1"
    cat <<EOF

====================================================================
  Nimbus OS A/B Fallback Verification Checklist (${fw})
====================================================================
Login on serial console (ttyS0) or TTY2: nimbus / nimbus

Phase 1 — Initial boot on Slot A (rootfs.0):
  rauc status
  findmnt -no OPTIONS /
  findmnt -no OPTIONS /data
  grub-editenv /boot/efi/grub/grubenv list
  echo "persist-ok" > /home/nimbus/.local/share/dev.nimbus.media/persist.txt

Phase 2 — Healthy A -> B update (rootfs.0 -> rootfs.1):
  sudo curl -fsSL http://10.0.2.2:${HTTP_PORT}/good.raucb -o /data/rauc/good.raucb
  sudo rauc install /data/rauc/good.raucb
  sudo reboot
  # After reboot into Slot B:
  rauc status                                           # Expect rootfs.1 (B) booted & good
  grub-editenv /boot/efi/grub/grubenv list              # Expect ORDER=B A, B_OK=1, B_TRY=0
  cat /home/nimbus/.local/share/dev.nimbus.media/persist.txt

Phase 3 — Broken B -> A update & automatic fallback back to Slot B:
  sudo curl -fsSL http://10.0.2.2:${HTTP_PORT}/bad.raucb -o /data/rauc/bad.raucb
  sudo rauc install /data/rauc/bad.raucb
  sudo reboot
  # Observe: GRUB boots Slot A (A_TRY=1) -> nimbus-boot-health fails & reboots
  #          -> GRUB skips Slot A and automatically falls back to Slot B (B_OK=1).
  rauc status                                           # Expect rootfs.1 (B) booted & good; rootfs.0 (A) bad
  grub-editenv /boot/efi/grub/grubenv list              # Expect A_OK=0, A_TRY=1, B_OK=1
  cat /home/nimbus/.local/share/dev.nimbus.media/persist.txt
====================================================================

EOF
}

detect_ovmf

if [[ "$DRY_RUN" == "1" ]]; then
    echo "[test-qemu] Dry-run OK (mode=${MODE}, auto=${AUTO_MODE}, memory=${MEMORY_MIB}MiB, cpus=${CPUS}, port=${HTTP_PORT})"
    echo "[test-qemu] OVMF_CODE=${OVMF_CODE:-<auto-detect on Linux host>}"
    echo "[test-qemu] OVMF_VARS=${OVMF_VARS:-<auto-detect on Linux host>}"
    print_checklist "${MODE^^}"
    exit 0
fi

if [[ "$AUTO_MODE" == "1" ]]; then
    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    command -v python3 >/dev/null 2>&1 || { echo "ERROR: python3 is required for --auto mode." >&2; exit 1; }
    [[ -n "$IMAGE_PATH" && -f "$IMAGE_PATH" ]] || { echo "ERROR: --image <path> is required for --auto mode." >&2; exit 1; }
    [[ -n "$GOOD_BUNDLE" && -f "$GOOD_BUNDLE" ]] || { echo "ERROR: --good-bundle <path> is required for --auto mode." >&2; exit 1; }
    [[ -n "$BAD_BUNDLE" && -f "$BAD_BUNDLE" ]] || { echo "ERROR: --bad-bundle <path> is required for --auto mode." >&2; exit 1; }
    auto_args=(
        --mode "$MODE"
        --image "$IMAGE_PATH"
        --good-bundle "$GOOD_BUNDLE"
        --bad-bundle "$BAD_BUNDLE"
        --memory "$MEMORY_MIB"
        --cpus "$CPUS"
    )
    [[ -n "$OVMF_CODE" ]] && auto_args+=(--ovmf-code "$OVMF_CODE")
    [[ -n "$OVMF_VARS" ]] && auto_args+=(--ovmf-vars "$OVMF_VARS")
    exec python3 "${SCRIPT_DIR}/test-qemu-auto.py" "${auto_args[@]}"
fi

command -v qemu-system-x86_64 >/dev/null 2>&1 || {
    echo "ERROR: qemu-system-x86_64 is required." >&2
    exit 1
}
[[ -n "$IMAGE_PATH" && -f "$IMAGE_PATH" ]] || {
    echo "ERROR: --image <path-to-Nimbus-OS.img> is required." >&2
    exit 1
}

WORK_DIR="$(mktemp -d /var/tmp/nimbus-qemu-test.XXXXXX)"
HTTP_PID=""
cleanup() {
    set +e
    if [[ -n "$HTTP_PID" ]]; then
        kill "$HTTP_PID" 2>/dev/null || true
    fi
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT

# Serve good/bad RAUC bundles over local HTTP if provided.
if [[ -n "$GOOD_BUNDLE" || -n "$BAD_BUNDLE" ]]; then
    mkdir -p "${WORK_DIR}/www"
    if [[ -n "$GOOD_BUNDLE" ]]; then
        [[ -f "$GOOD_BUNDLE" ]] || { echo "ERROR: --good-bundle not found: ${GOOD_BUNDLE}" >&2; exit 1; }
        ln -sf "$(readlink -f "$GOOD_BUNDLE")" "${WORK_DIR}/www/good.raucb"
    fi
    if [[ -n "$BAD_BUNDLE" ]]; then
        [[ -f "$BAD_BUNDLE" ]] || { echo "ERROR: --bad-bundle not found: ${BAD_BUNDLE}" >&2; exit 1; }
        ln -sf "$(readlink -f "$BAD_BUNDLE")" "${WORK_DIR}/www/bad.raucb"
    fi
    if command -v python3 >/dev/null 2>&1; then
        python3 -m http.server "$HTTP_PORT" --bind 127.0.0.1 --directory "${WORK_DIR}/www" >/dev/null 2>&1 &
        HTTP_PID=$!
        echo "[test-qemu] Serving test bundles at http://10.0.2.2:${HTTP_PORT}/ (PID ${HTTP_PID})"
    fi
fi

KVM_ARGS=()
if [[ -r /dev/kvm && -w /dev/kvm ]]; then
    KVM_ARGS=(-enable-kvm -cpu host)
fi

run_vm() {
    local fw="$1"
    local disk_copy="${WORK_DIR}/disk-${fw}.img"
    cp --sparse=auto "$IMAGE_PATH" "$disk_copy"

    local qemu_args=(
        -m "$MEMORY_MIB"
        -smp "$CPUS"
        "${KVM_ARGS[@]}"
        -drive "format=raw,file=${disk_copy},if=virtio"
        -device virtio-vga
        -nographic
        -serial mon:stdio
        -netdev "user,id=n0"
        -device "virtio-net-pci,netdev=n0"
    )

    if [[ "$fw" == "uefi" ]]; then
        [[ -n "$OVMF_CODE" && -f "$OVMF_CODE" ]] || { echo "ERROR: OVMF_CODE.fd not found (install ovmf or pass --ovmf-code)." >&2; exit 1; }
        [[ -n "$OVMF_VARS" && -f "$OVMF_VARS" ]] || { echo "ERROR: OVMF_VARS.fd not found (install ovmf or pass --ovmf-vars)." >&2; exit 1; }
        local vars_copy="${WORK_DIR}/ovmf-vars-${fw}.fd"
        cp "$OVMF_VARS" "$vars_copy"
        qemu_args+=(
            -drive "if=pflash,format=raw,readonly=on,file=${OVMF_CODE}"
            -drive "if=pflash,format=raw,file=${vars_copy}"
        )
    fi

    print_checklist "${fw^^}"
    echo "[test-qemu] Booting ${fw^^} VM (press Ctrl-A then X to exit QEMU)..."
    qemu-system-x86_64 "${qemu_args[@]}"
}

if [[ "$MODE" == "uefi" || "$MODE" == "both" ]]; then
    run_vm "uefi"
fi
if [[ "$MODE" == "bios" || "$MODE" == "both" ]]; then
    run_vm "bios"
fi
