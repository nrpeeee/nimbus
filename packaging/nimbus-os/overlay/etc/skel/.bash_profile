# Nimbus OS TTY1 auto-launch profile
if [[ -z "${WAYLAND_DISPLAY:-}" && "$(tty 2>/dev/null || true)" == "/dev/tty1" ]]; then
    if ! grep -qw 'nimbus\.headless_test=1' /proc/cmdline 2>/dev/null; then
        exec /usr/local/bin/nimbus-kiosk-session
    fi
fi
