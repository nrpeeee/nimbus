# Nimbus OS TTY1 auto-launch profile
if [[ -z "${WAYLAND_DISPLAY:-}" && "$(tty 2>/dev/null || true)" == "/dev/tty1" ]]; then
    if [[ -f /run/live/medium/live/filesystem.squashfs ]] && grep -qw 'nimbus\.install=1' /proc/cmdline 2>/dev/null; then
        sudo /usr/local/sbin/install-nimbus-os
        echo ""
        echo "Installer exited. Starting Nimbus OS live session in 3 seconds..."
        sleep 3
    fi
    exec /usr/local/bin/nimbus-kiosk-session
fi
