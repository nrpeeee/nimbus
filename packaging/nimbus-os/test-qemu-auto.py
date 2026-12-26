#!/usr/bin/env python3
"""Automated QEMU serial-console test driver for Nimbus OS A/B (RAUC + GRUB).

Runs Phases 1, 2, and 3 deterministically against fresh disposable copies of the
Nimbus OS raw disk image in UEFI (OVMF) and/or Legacy BIOS (SeaBIOS) modes.
Uses only Python 3 standard library modules (no external pexpect dependency).
"""

from __future__ import annotations

import argparse
import functools
import http.server
import os
import pty
import re
import select
import shutil
import signal
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path

PROMPT_MARKER = "__NIMBUS_AUTO_PROMPT__ "
ANSI_ESCAPE_RE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07|\r")


@dataclass
class AssertionResult:
    phase: str
    name: str
    passed: bool
    detail: str = ""


@dataclass
class ModeReport:
    mode: str
    assertions: list[AssertionResult] = field(default_factory=list)
    error: str | None = None
    console_tail: str = ""

    @property
    def passed(self) -> bool:
        return self.error is None and all(a.passed for a in self.assertions)


class QuietHTTPHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        return


class ReusableTCPServer(socketserver.ThreadingMixIn, socketserver.TCPServer):
    allow_reuse_address = True
    daemon_threads = True


def start_bundle_server(www_dir: Path, port: int) -> tuple[ReusableTCPServer, int]:
    handler = functools.partial(QuietHTTPHandler, directory=str(www_dir))
    server = ReusableTCPServer(("127.0.0.1", port), handler)
    actual_port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, actual_port


def detect_ovmf(code_override: str, vars_override: str) -> tuple[Path, Path]:
    code_candidates = [
        code_override,
        "/usr/share/OVMF/OVMF_CODE_4M.fd",
        "/usr/share/OVMF/OVMF_CODE.fd",
        "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
        "/usr/share/edk2/ovmf/OVMF_CODE.fd",
    ]
    vars_candidates = [
        vars_override,
        "/usr/share/OVMF/OVMF_VARS_4M.fd",
        "/usr/share/OVMF/OVMF_VARS.fd",
        "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
        "/usr/share/edk2/ovmf/OVMF_VARS.fd",
    ]
    code = next((Path(c) for c in code_candidates if c and Path(c).is_file()), None)
    vars_p = next((Path(c) for c in vars_candidates if c and Path(c).is_file()), None)
    if not code or not vars_p:
        raise FileNotFoundError(
            f"OVMF firmware not found (code={code}, vars={vars_p}). Install ovmf or pass --ovmf-code/--ovmf-vars."
        )
    return code, vars_p


class SerialVM:
    def __init__(self, cmd: list[str], log_path: Path) -> None:
        self.cmd = cmd
        self.log_path = log_path
        self.master_fd, self.slave_fd = pty.openpty()
        self.log_file = log_path.open("wb")
        self.buf = ""
        self.full_log = ""
        self.proc = subprocess.Popen(
            cmd,
            stdin=self.slave_fd,
            stdout=self.slave_fd,
            stderr=self.slave_fd,
            close_fds=True,
            preexec_fn=os.setsid,
        )
        os.close(self.slave_fd)
        self.slave_fd = -1

    def close(self) -> None:
        if self.proc.poll() is None:
            try:
                os.killpg(os.getpgid(self.proc.pid), signal.SIGTERM)
                self.proc.wait(timeout=5)
            except Exception:
                try:
                    os.killpg(os.getpgid(self.proc.pid), signal.SIGKILL)
                    self.proc.wait(timeout=5)
                except Exception:
                    pass
        if self.master_fd >= 0:
            try:
                os.close(self.master_fd)
            except OSError:
                pass
            self.master_fd = -1
        try:
            self.log_file.close()
        except OSError:
            pass

    def send(self, text: str) -> None:
        os.write(self.master_fd, text.encode("utf-8"))

    def clear_buffer(self) -> None:
        self.buf = ""

    def read_until(self, pattern: str | re.Pattern[str], timeout: float) -> tuple[str, re.Match[str]]:
        regex = re.compile(pattern) if isinstance(pattern, str) else pattern
        deadline = time.monotonic() + timeout
        while True:
            match = regex.search(self.buf)
            if match:
                before = self.buf[: match.start()]
                self.buf = self.buf[match.end() :]
                return before, match

            remaining = deadline - time.monotonic()
            if remaining <= 0:
                tail = self.full_log[-4000:]
                raise TimeoutError(
                    f"Timed out after {timeout:.0f}s waiting for pattern {regex.pattern!r}.\n"
                    f"--- Console tail ---\n{tail}"
                )

            if self.proc.poll() is not None:
                # Drain any remaining bytes before raising.
                try:
                    rlist, _, _ = select.select([self.master_fd], [], [], 0.1)
                    if rlist:
                        chunk = os.read(self.master_fd, 4096)
                        if chunk:
                            self._ingest(chunk)
                            match = regex.search(self.buf)
                            if match:
                                before = self.buf[: match.start()]
                                self.buf = self.buf[match.end() :]
                                return before, match
                except OSError:
                    pass
                tail = self.full_log[-4000:]
                raise RuntimeError(
                    f"QEMU exited unexpectedly with code {self.proc.returncode} while waiting for {regex.pattern!r}.\n"
                    f"--- Console tail ---\n{tail}"
                )

            rlist, _, _ = select.select([self.master_fd], [], [], min(0.5, remaining))
            if rlist:
                try:
                    chunk = os.read(self.master_fd, 4096)
                except OSError:
                    chunk = b""
                if chunk:
                    self._ingest(chunk)

    def _ingest(self, chunk: bytes) -> None:
        self.log_file.write(chunk)
        self.log_file.flush()
        decoded = chunk.decode("utf-8", errors="replace")
        cleaned = ANSI_ESCAPE_RE.sub("", decoded)
        self.buf += cleaned
        self.full_log += cleaned
        if len(self.buf) > 200_000:
            self.buf = self.buf[-100_000:]
        if len(self.full_log) > 400_000:
            self.full_log = self.full_log[-200_000:]

    def login(self, user: str = "nimbus", password: str = "nimbus", timeout: float = 240.0) -> None:
        self.read_until(r"login:\s*", timeout=timeout)
        self.send(f"{user}\n")
        self.read_until(r"Password:\s*", timeout=30.0)
        self.send(f"{password}\n")
        # Wait for the real interactive shell prompt (not '#1' in the kernel MOTD banner).
        self.read_until(rf"{re.escape(user)}@[^:\s]+:[^$#]*[$#]\s*", timeout=30.0)
        # Disable echo and bracketed paste, and split the prompt marker so TTY echo never falsely matches.
        self.send("stty -echo; bind 'set enable-bracketed-paste off' 2>/dev/null || true; export PS1='__NIMBUS_''AUTO_PROMPT__ '\n")
        self.read_until(re.escape(PROMPT_MARKER), timeout=20.0)

    def run_cmd(self, cmd: str, timeout: float = 60.0) -> tuple[int, str]:
        self.clear_buffer()
        wrapped = f"{cmd}; printf '__RC__%d__\\n' $?\n"
        self.send(wrapped)
        out, _ = self.read_until(re.escape(PROMPT_MARKER), timeout=timeout)
        cleaned = ANSI_ESCAPE_RE.sub("", out)
        rc_match = re.search(r"__RC__(\d+)__", cleaned)
        if not rc_match:
            raise RuntimeError(f"Failed to parse return code for command {cmd!r}. Output:\n{cleaned}")
        rc = int(rc_match.group(1))
        body = cleaned[: rc_match.start()].strip()
        return rc, body

    def sudo_cmd(self, cmd: str, password: str = "nimbus", timeout: float = 120.0) -> tuple[int, str]:
        # Pipe password to sudo -S -p '' so sudo never hangs waiting on a prompt.
        safe_cmd = f"printf '%s\\n' '{password}' | sudo -S -p '' {cmd}"
        return self.run_cmd(safe_cmd, timeout=timeout)


def wait_boot_health(vm: SerialVM, timeout: float = 120.0) -> tuple[str, str]:
    cmd = (
        "for i in $(seq 1 90); do "
        "st=$(systemctl show -p ActiveState --value nimbus-boot-health.service 2>/dev/null || true); "
        "res=$(systemctl show -p Result --value nimbus-boot-health.service 2>/dev/null || true); "
        "if [ \"$st\" != \"activating\" ] && [ -n \"$st\" ]; then "
        "echo \"STATE=$st RESULT=$res\"; break; "
        "fi; sleep 1; done"
    )
    _, out = vm.run_cmd(cmd, timeout=timeout)
    st_m = re.search(r"STATE=(\S+)", out)
    res_m = re.search(r"RESULT=(\S+)", out)
    return (st_m.group(1) if st_m else "unknown", res_m.group(1) if res_m else "unknown")


def parse_grubenv(text: str) -> dict[str, str]:
    env: dict[str, str] = {}
    for line in text.splitlines():
        line = line.strip()
        if "=" in line:
            k, v = line.split("=", 1)
            env[k.strip()] = v.strip()
    return env


def parse_rauc_slots(rauc_status_text: str) -> dict[str, dict[str, str]]:
    """Parse key fields for rootfs.0 and rootfs.1 from `rauc status` output."""
    slots: dict[str, dict[str, str]] = {}
    current: str | None = None
    for line in rauc_status_text.splitlines():
        m = re.search(r"\[(rootfs\.\d+)\]", line)
        if m:
            current = m.group(1)
            slots[current] = {"header": line.strip(), "boot_status": ""}
            continue
        if current:
            bs = re.search(r"boot status:\s*(\S+)", line)
            if bs:
                slots[current]["boot_status"] = bs.group(1)
            bn = re.search(r"bootname:\s*(\S+)", line)
            if bn:
                slots[current]["bootname"] = bn.group(1)
    return slots


def slot_is_booted(slot_info: dict[str, str]) -> bool:
    return "booted" in slot_info.get("header", "").lower()


def run_mode(
    mode: str,
    image_path: Path,
    good_bundle: Path,
    bad_bundle: Path,
    ovmf_code: Path | None,
    ovmf_vars: Path | None,
    memory_mib: int,
    cpus: int,
    http_port: int,
    boot_timeout: float,
    install_timeout: float,
    work_dir: Path,
) -> ModeReport:
    report = ModeReport(mode=mode)
    disk_copy = work_dir / f"disk-{mode}.img"
    log_path = work_dir / f"qemu-{mode}.log"

    print(f"\n[{mode.upper()}] Creating fresh copy of {image_path.name} -> {disk_copy}...", flush=True)
    subprocess.run(["cp", "--sparse=auto", str(image_path), str(disk_copy)], check=True)

    qemu_cmd = [
        "qemu-system-x86_64",
        "-m",
        str(memory_mib),
        "-smp",
        str(cpus),
    ]
    if os.access("/dev/kvm", os.R_OK | os.W_OK):
        qemu_cmd += ["-enable-kvm", "-cpu", "host"]
    qemu_cmd += [
        "-drive",
        f"format=raw,file={disk_copy},if=virtio",
        "-nographic",
        "-monitor",
        "none",
        "-serial",
        "stdio",
        "-netdev",
        "user,id=n0",
        "-device",
        "virtio-net-pci,netdev=n0",
    ]
    if mode == "uefi":
        assert ovmf_code is not None and ovmf_vars is not None
        vars_copy = work_dir / f"ovmf-vars-{mode}.fd"
        shutil.copyfile(ovmf_vars, vars_copy)
        qemu_cmd += [
            "-drive",
            f"if=pflash,format=raw,readonly=on,file={ovmf_code}",
            "-drive",
            f"if=pflash,format=raw,file={vars_copy}",
        ]

    def record(phase: str, name: str, ok: bool, detail: str = "") -> None:
        report.assertions.append(AssertionResult(phase=phase, name=name, passed=ok, detail=detail))
        tag = "PASS" if ok else "FAIL"
        print(f"  [{mode.upper()}][{phase}] {tag}: {name}" + (f" ({detail})" if detail else ""), flush=True)

    vm = SerialVM(qemu_cmd, log_path)
    try:
        # ------------------------------------------------------------------
        # Phase 1: Initial boot on Slot A (rootfs.0)
        # ------------------------------------------------------------------
        print(f"[{mode.upper()}] Booting VM (Phase 1 — Slot A)...", flush=True)
        vm.login(timeout=boot_timeout)
        state, result = wait_boot_health(vm)
        record("Phase 1", "nimbus-boot-health settled", result == "success", f"state={state}, result={result}")

        rc_efi, _ = vm.run_cmd("test -d /sys/firmware/efi")
        if mode == "uefi":
            record("Phase 1", "UEFI firmware active (/sys/firmware/efi exists)", rc_efi == 0, f"rc={rc_efi}")
        else:
            record("Phase 1", "Legacy BIOS firmware active (/sys/firmware/efi absent)", rc_efi != 0, f"rc={rc_efi}")

        _, rauc_out = vm.sudo_cmd("rauc status")
        slots = parse_rauc_slots(rauc_out)
        s0 = slots.get("rootfs.0", {})
        record(
            "Phase 1",
            "Booted from rootfs.0 (A) good",
            slot_is_booted(s0) and s0.get("boot_status") == "good",
            f"header={s0.get('header', 'missing')}, boot_status={s0.get('boot_status', 'missing')}",
        )

        _, root_opts = vm.run_cmd("findmnt -no OPTIONS /")
        root_opt_list = [o.strip() for o in root_opts.split(",")]
        record("Phase 1", "/ mounted read-only (ro)", "ro" in root_opt_list, f"opts={root_opts}")

        _, data_opts = vm.run_cmd("findmnt -no OPTIONS /data")
        data_opt_list = [o.strip() for o in data_opts.split(",")]
        record("Phase 1", "/data mounted read-write (rw)", "rw" in data_opt_list, f"opts={data_opts}")

        rc_p, _ = vm.run_cmd(
            "mkdir -p /home/nimbus/.local/share/dev.nimbus.media && "
            "printf 'persist-ok\\n' > /home/nimbus/.local/share/dev.nimbus.media/persist.txt && "
            "sync"
        )
        record("Phase 1", "Write persist-ok sentinel to /data", rc_p == 0, f"rc={rc_p}")

        # ------------------------------------------------------------------
        # Phase 2: Healthy A -> B update (good.raucb = 0.5.1)
        # ------------------------------------------------------------------
        print(f"[{mode.upper()}] Phase 2 — Downloading & installing {good_bundle.name}...", flush=True)
        rc_dl, dl_out = vm.sudo_cmd(
            f"curl -fsSL http://10.0.2.2:{http_port}/good.raucb -o /data/rauc/good.raucb",
            timeout=install_timeout,
        )
        record("Phase 2", "Download good.raucb (0.5.1)", rc_dl == 0, dl_out[-200:] if rc_dl else "ok")
        if rc_dl != 0:
            raise RuntimeError(f"Failed to download good.raucb: {dl_out}")

        rc_inst, inst_out = vm.sudo_cmd("rauc install /data/rauc/good.raucb", timeout=install_timeout)
        record("Phase 2", "rauc install good.raucb", rc_inst == 0, inst_out[-200:] if rc_inst else "ok")
        if rc_inst != 0:
            raise RuntimeError(f"rauc install good.raucb failed: {inst_out}")

        print(f"[{mode.upper()}] Phase 2 — Rebooting into Slot B...", flush=True)
        vm.clear_buffer()
        vm.send("printf 'nimbus\\n' | sudo -S -p '' reboot\n")
        vm.login(timeout=boot_timeout)
        state, result = wait_boot_health(vm)
        record("Phase 2", "nimbus-boot-health settled on Slot B", result == "success", f"state={state}, result={result}")

        _, rauc_out = vm.sudo_cmd("rauc status")
        slots = parse_rauc_slots(rauc_out)
        s1 = slots.get("rootfs.1", {})
        record(
            "Phase 2",
            "Booted from rootfs.1 (B) good",
            slot_is_booted(s1) and s1.get("boot_status") == "good",
            f"header={s1.get('header', 'missing')}, boot_status={s1.get('boot_status', 'missing')}",
        )

        _, env_out = vm.sudo_cmd("grub-editenv /boot/efi/grub/grubenv list")
        env = parse_grubenv(env_out)
        record("Phase 2", "grubenv ORDER=B A", env.get("ORDER") == "B A", f"ORDER={env.get('ORDER')!r}")
        record("Phase 2", "grubenv B_OK=1", env.get("B_OK") == "1", f"B_OK={env.get('B_OK')!r}")
        record("Phase 2", "grubenv B_TRY=0", env.get("B_TRY") == "0", f"B_TRY={env.get('B_TRY')!r}")

        _, persist_out = vm.run_cmd("cat /home/nimbus/.local/share/dev.nimbus.media/persist.txt")
        record("Phase 2", "persist-ok intact across A->B update", persist_out.strip() == "persist-ok", f"got={persist_out.strip()!r}")

        # ------------------------------------------------------------------
        # Phase 3: Broken B -> A update (bad.raucb = 0.5.2-bad) + fallback to B
        # ------------------------------------------------------------------
        print(f"[{mode.upper()}] Phase 3 — Downloading & installing {bad_bundle.name}...", flush=True)
        rc_dl2, dl2_out = vm.sudo_cmd(
            f"curl -fsSL http://10.0.2.2:{http_port}/bad.raucb -o /data/rauc/bad.raucb",
            timeout=install_timeout,
        )
        record("Phase 3", "Download bad.raucb (0.5.2-bad)", rc_dl2 == 0, dl2_out[-200:] if rc_dl2 else "ok")
        if rc_dl2 != 0:
            raise RuntimeError(f"Failed to download bad.raucb: {dl2_out}")

        rc_inst2, inst2_out = vm.sudo_cmd("rauc install /data/rauc/bad.raucb", timeout=install_timeout)
        record("Phase 3", "rauc install bad.raucb", rc_inst2 == 0, inst2_out[-200:] if rc_inst2 else "ok")
        if rc_inst2 != 0:
            raise RuntimeError(f"rauc install bad.raucb failed: {inst2_out}")

        print(f"[{mode.upper()}] Phase 3 — Rebooting into broken Slot A and waiting for automatic fallback to Slot B...", flush=True)
        vm.clear_buffer()
        vm.send("printf 'nimbus\\n' | sudo -S -p '' reboot\n")

        # Slot A may reboot before ttyS0 prints `login:` OR shortly after.
        # Loop until we are logged into Slot B (rauc.slot=B).
        fallback_deadline = time.monotonic() + min(150.0, boot_timeout)
        landed_on_b = False
        saw_slot_a_attempt = False
        while time.monotonic() < fallback_deadline:
            remaining = max(10.0, fallback_deadline - time.monotonic())
            try:
                vm.login(timeout=min(60.0, remaining))
                _, cmdline = vm.run_cmd("cat /proc/cmdline", timeout=20.0)
                if "rauc.slot=B" in cmdline:
                    landed_on_b = True
                    break
                if "rauc.slot=A" in cmdline:
                    saw_slot_a_attempt = True
                    print(f"  [{mode.upper()}][Phase 3] Observed Slot A boot before forced fallback reboot; checking health status...", flush=True)
                    _, h_status = vm.sudo_cmd("systemctl status nimbus-boot-health.service --no-pager -l", timeout=15.0)
                    _, h_env = vm.sudo_cmd("grub-editenv /boot/efi/grub/grubenv list", timeout=15.0)
                    print(f"  [{mode.upper()}][Phase 3] Slot A grubenv:\n{h_env}\n  Slot A health status:\n{h_status}", flush=True)
                    if "NOT forcing reboot" in h_status:
                        print(f"  [{mode.upper()}][Phase 3] Slot A nimbus-boot-health refused to reboot; aborting fallback wait early.", flush=True)
                        break
                    # Wait briefly to see if Slot A triggers an automatic reboot on its own.
                    continue
            except (TimeoutError, RuntimeError):
                # Interrupted mid-login or mid-command by Slot A's forced reboot; retry waiting for next login.
                if "force-health-fail" in vm.full_log or "HEALTH CHECK FAILED" in vm.full_log or "rauc.slot=A" in vm.full_log:
                    saw_slot_a_attempt = True
                continue

        record(
            "Phase 3",
            "Automatic fallback landed back on Slot B",
            landed_on_b,
            f"saw_slot_a_attempt={saw_slot_a_attempt}",
        )
        if not landed_on_b:
            raise RuntimeError("VM did not land back on Slot B within fallback timeout.")

        state, result = wait_boot_health(vm)
        record("Phase 3", "nimbus-boot-health settled after fallback", result == "success", f"state={state}, result={result}")

        _, rauc_out = vm.sudo_cmd("rauc status")
        slots = parse_rauc_slots(rauc_out)
        s0 = slots.get("rootfs.0", {})
        s1 = slots.get("rootfs.1", {})
        record(
            "Phase 3",
            "Booted from rootfs.1 (B) good",
            slot_is_booted(s1) and s1.get("boot_status") == "good",
            f"header={s1.get('header', 'missing')}, boot_status={s1.get('boot_status', 'missing')}",
        )
        record(
            "Phase 3",
            "Broken rootfs.0 (A) marked bad",
            s0.get("boot_status") == "bad",
            f"header={s0.get('header', 'missing')}, boot_status={s0.get('boot_status', 'missing')}",
        )

        _, env_out = vm.sudo_cmd("grub-editenv /boot/efi/grub/grubenv list")
        env = parse_grubenv(env_out)
        record("Phase 3", "grubenv A_OK=0", env.get("A_OK") == "0", f"A_OK={env.get('A_OK')!r}")
        record("Phase 3", "grubenv B_OK=1", env.get("B_OK") == "1", f"B_OK={env.get('B_OK')!r}")

        _, persist_out = vm.run_cmd("cat /home/nimbus/.local/share/dev.nimbus.media/persist.txt")
        record("Phase 3", "persist-ok intact after B->A fallback", persist_out.strip() == "persist-ok", f"got={persist_out.strip()!r}")

    except Exception as exc:
        report.error = str(exc)
        report.console_tail = vm.full_log[-6000:]
    finally:
        if not report.passed and not report.console_tail:
            report.console_tail = vm.full_log[-6000:]
        vm.close()
        try:
            disk_copy.unlink(missing_ok=True)
        except OSError:
            pass

    return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Automated QEMU A/B fallback verifier for Nimbus OS")
    parser.add_argument("--mode", choices=["uefi", "bios", "both"], default="both")
    parser.add_argument("--image", required=True, help="Path to Nimbus-OS-0.5.0-amd64.img")
    parser.add_argument("--good-bundle", required=True, help="Path to healthy .raucb (0.5.1)")
    parser.add_argument("--bad-bundle", required=True, help="Path to broken .raucb (0.5.2-bad)")
    parser.add_argument("--ovmf-code", default="")
    parser.add_argument("--ovmf-vars", default="")
    parser.add_argument("--memory", type=int, default=2048)
    parser.add_argument("--cpus", type=int, default=2)
    parser.add_argument("--port", type=int, default=0, help="Host HTTP port (0 = auto-assign free port)")
    parser.add_argument("--boot-timeout", type=float, default=300.0)
    parser.add_argument("--install-timeout", type=float, default=420.0)
    args = parser.parse_args()

    image_path = Path(args.image).resolve()
    good_bundle = Path(args.good_bundle).resolve()
    bad_bundle = Path(args.bad_bundle).resolve()
    for label, p in [("image", image_path), ("good-bundle", good_bundle), ("bad-bundle", bad_bundle)]:
        if not p.is_file():
            print(f"ERROR: --{label} not found: {p}", file=sys.stderr)
            return 2

    modes = ["uefi", "bios"] if args.mode == "both" else [args.mode]
    ovmf_code: Path | None = None
    ovmf_vars: Path | None = None
    if "uefi" in modes:
        ovmf_code, ovmf_vars = detect_ovmf(args.ovmf_code, args.ovmf_vars)

    with tempfile.TemporaryDirectory(prefix="nimbus-qemu-auto.", dir="/var/tmp") as tmp:
        work_dir = Path(tmp)
        www_dir = work_dir / "www"
        www_dir.mkdir()
        (www_dir / "good.raucb").symlink_to(good_bundle)
        (www_dir / "bad.raucb").symlink_to(bad_bundle)

        server, actual_port = start_bundle_server(www_dir, args.port)
        print(f"[auto] Serving bundles on http://127.0.0.1:{actual_port}/ (QEMU guest: http://10.0.2.2:{actual_port}/)", flush=True)

        reports: list[ModeReport] = []
        try:
            for mode in modes:
                reports.append(
                    run_mode(
                        mode=mode,
                        image_path=image_path,
                        good_bundle=good_bundle,
                        bad_bundle=bad_bundle,
                        ovmf_code=ovmf_code,
                        ovmf_vars=ovmf_vars,
                        memory_mib=args.memory,
                        cpus=args.cpus,
                        http_port=actual_port,
                        boot_timeout=args.boot_timeout,
                        install_timeout=args.install_timeout,
                        work_dir=work_dir,
                    )
                )
        finally:
            server.shutdown()
            server.server_close()

    print("\n====================================================================")
    print("              Nimbus OS A/B Fallback Test Summary")
    print("====================================================================")
    overall_ok = True
    for r in reports:
        status = "PASS" if r.passed else "FAIL"
        print(f"\nMode: {r.mode.upper()} -> {status}")
        for a in r.assertions:
            mark = "PASS" if a.passed else "FAIL"
            print(f"  [{mark}] {a.phase} | {a.name}" + (f" — {a.detail}" if a.detail else ""))
        if r.error:
            print(f"  [ERROR] {r.error}")
        if not r.passed:
            overall_ok = False
            if r.console_tail:
                print(f"\n--- {r.mode.upper()} Console Output Tail ---\n{r.console_tail}\n--- End Tail ---")
    print("\n====================================================================")
    print(f"OVERALL: {'PASS' if overall_ok else 'FAIL'}")
    print("====================================================================")
    return 0 if overall_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
