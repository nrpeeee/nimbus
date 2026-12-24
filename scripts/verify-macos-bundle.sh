#!/usr/bin/env bash
# Verify that a macOS Nimbus.app bundle is standalone:
# - contains the expected executable, resources, and arm64 libmpv.2.dylib
# - has zero /opt/homebrew or /usr/local dylib or rpath references in the binary or bundled frameworks
# - every @executable_path/../Frameworks/ reference resolves to a bundled file
# - passes codesign --verify
#
# Usage: scripts/verify-macos-bundle.sh <path/to/Nimbus.app>
set -euo pipefail

app="${1:-}"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

[[ -n "$app" && -d "$app" ]] || fail "app bundle not found: $app"
plist="$app/Contents/Info.plist"
[[ -f "$plist" ]] || fail "Info.plist missing: $plist"

exec_name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")"
main_bin="$app/Contents/MacOS/$exec_name"
[[ -x "$main_bin" ]] || fail "main executable missing or not executable: $main_bin"

for res in LICENSE.txt THIRD_PARTY_NOTICES.md; do
  [[ -f "$app/Contents/Resources/$res" ]] || fail "missing resource: Contents/Resources/$res"
done

fw="$app/Contents/Frameworks"
libmpv="$fw/libmpv.2.dylib"
[[ -f "$libmpv" ]] || fail "bundled libmpv.2.dylib missing: $libmpv"

archs="$(lipo -archs "$libmpv")"
grep -qw 'arm64' <<<"$archs" || fail "libmpv.2.dylib is not arm64 (archs: $archs)"
bin_archs="$(lipo -archs "$main_bin")"
grep -qw 'arm64' <<<"$bin_archs" || fail "main executable is not arm64 (archs: $bin_archs)"

python3 - "$main_bin" "$fw" <<'PY'
import glob
import os
import subprocess
import sys

main_bin, fw = sys.argv[1:3]
install_prefix = "@executable_path/../Frameworks/"

targets = [main_bin] + sorted(glob.glob(os.path.join(fw, "*.dylib")))
errors = []

for target in targets:
    out = subprocess.check_output(["otool", "-L", target], text=True)
    for line in out.splitlines()[1:]:
        line = line.strip()
        if not line:
            continue
        dep = line.split(" (", 1)[0].strip()
        if dep.startswith(("/opt/homebrew", "/usr/local")):
            errors.append(f"{target}: external Homebrew/local reference: {dep}")
        elif dep.startswith(("@rpath/", "@loader_path/")):
            errors.append(f"{target}: unresolved relative reference: {dep}")
        elif dep.startswith(install_prefix):
            name = dep[len(install_prefix):]
            if not os.path.isfile(os.path.join(fw, name)):
                errors.append(f"{target}: missing bundled framework {name} (from {dep})")
        elif not dep.startswith(("/System/Library/", "/usr/lib/")):
            errors.append(f"{target}: unexpected non-system dylib reference: {dep}")

    load_cmds = subprocess.check_output(["otool", "-l", target], text=True)
    lines = load_cmds.splitlines()
    for i, line in enumerate(lines):
        if "cmd LC_RPATH" in line:
            for j in range(i + 1, min(i + 6, len(lines))):
                s = lines[j].strip()
                if s.startswith("path "):
                    rpath = s[len("path "):].split(" (offset", 1)[0].strip()
                    if rpath.startswith(("/opt/homebrew", "/usr/local")):
                        errors.append(f"{target}: forbidden LC_RPATH: {rpath}")
                    break

if errors:
    for e in errors:
        print(f"FAIL: {e}", file=sys.stderr)
    sys.exit(1)

print(f"Verified {len(targets)} Mach-O files: zero /opt/homebrew or /usr/local references")
PY

codesign --verify --deep --strict "$app" || fail "codesign verification failed for $app"
echo "OK: $app passed standalone verification"
