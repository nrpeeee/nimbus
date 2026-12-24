#!/usr/bin/env bash
# Bundle Homebrew libmpv.2.dylib and all of its transitive non-system dylibs into
# Nimbus.app/Contents/Frameworks/ with @executable_path/../Frameworks/ install names,
# then ad-hoc sign the frameworks and app bundle so it runs standalone on Apple Silicon
# Macs without Homebrew installed.
#
# Usage: scripts/bundle-macos-libmpv.sh <path/to/Nimbus.app>
set -euo pipefail

app="${1:-}"
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

[[ -n "$app" && -d "$app" ]] || fail "app bundle not found: $app"
command -v brew >/dev/null || fail "Homebrew (brew) is required"
command -v dylibbundler >/dev/null || fail "dylibbundler is required (brew install dylibbundler)"
command -v otool >/dev/null || fail "otool is required"
command -v install_name_tool >/dev/null || fail "install_name_tool is required"
command -v codesign >/dev/null || fail "codesign is required"
command -v python3 >/dev/null || fail "python3 is required"

brew_prefix="$(brew --prefix)"
mpv_prefix="$(brew --prefix mpv)"
src_libmpv="$mpv_prefix/lib/libmpv.2.dylib"
[[ -f "$src_libmpv" ]] || fail "libmpv.2.dylib not found at $src_libmpv (brew install mpv)"

fw="$app/Contents/Frameworks"
mkdir -p "$fw"

# Dereference Homebrew symlinks so Contents/Frameworks holds real Mach-O files.
cp -L "$src_libmpv" "$fw/libmpv.2.dylib"
chmod 755 "$fw/libmpv.2.dylib"

# Bundle transitive Homebrew dependencies and rewrite install names.
dylibbundler \
  -cd -of -b \
  -x "$fw/libmpv.2.dylib" \
  -d "$fw" \
  -p "@executable_path/../Frameworks/" \
  -s "$brew_prefix/lib"

# Fixed-point pass: catch any remaining /opt/homebrew, /usr/local, @rpath, or @loader_path
# references that dylibbundler did not rewrite, normalize LC_ID_DYLIB, and strip Homebrew LC_RPATHs.
python3 - "$app" "$fw" "$brew_prefix" <<'PY'
import glob
import os
import shutil
import subprocess
import sys

app, fw, brew_prefix = sys.argv[1:4]
install_prefix = "@executable_path/../Frameworks/"

def run(cmd):
    return subprocess.check_output(cmd, text=True)

plist_exec = run(["/usr/libexec/PlistBuddy", "-c", "Print :CFBundleExecutable", os.path.join(app, "Contents", "Info.plist")]).strip()
main_bin = os.path.join(app, "Contents", "MacOS", plist_exec)

def otool_deps(path):
    out = run(["otool", "-L", path])
    deps = []
    for line in out.splitlines()[1:]:
        line = line.strip()
        if not line:
            continue
        dep = line.split(" (", 1)[0].strip()
        deps.append(dep)
    return deps

def otool_rpaths(path):
    out = run(["otool", "-l", path])
    rpaths = []
    lines = out.splitlines()
    for i, line in enumerate(lines):
        if "cmd LC_RPATH" in line:
            for j in range(i + 1, min(i + 6, len(lines))):
                s = lines[j].strip()
                if s.startswith("path "):
                    rpaths.append(s[len("path "):].split(" (offset", 1)[0].strip())
                    break
    return rpaths

def find_brew_dylib(basename):
    candidates = [
        os.path.join(brew_prefix, "lib", basename),
    ]
    candidates.extend(glob.glob(os.path.join(brew_prefix, "opt", "*", "lib", basename)))
    candidates.extend(glob.glob(os.path.join(brew_prefix, "Cellar", "*", "*", "lib", basename)))
    for c in candidates:
        if os.path.isfile(c):
            return os.path.realpath(c)
    return None

def ensure_copied(src_path, basename):
    dst = os.path.join(fw, basename)
    if not os.path.exists(dst):
        shutil.copyfile(os.path.realpath(src_path), dst)
        os.chmod(dst, 0o755)
        return True
    os.chmod(dst, 0o755)
    return False

for _ in range(16):
    changed = False
    dylibs = sorted(glob.glob(os.path.join(fw, "*.dylib")))
    targets = [main_bin] + dylibs

    for dylib in dylibs:
        os.chmod(dylib, 0o755)
        want_id = install_prefix + os.path.basename(dylib)
        cur_id = run(["otool", "-D", dylib]).splitlines()
        cur_id = cur_id[1].strip() if len(cur_id) > 1 else ""
        if cur_id != want_id:
            subprocess.check_call(["install_name_tool", "-id", want_id, dylib])
            changed = True

    for target in targets:
        for dep in otool_deps(target):
            if dep.startswith(("/System/Library/", "/usr/lib/", install_prefix)):
                continue
            basename = os.path.basename(dep)
            if dep.startswith(("/opt/homebrew/", "/usr/local/")):
                if os.path.isfile(dep):
                    src = os.path.realpath(dep)
                else:
                    src = find_brew_dylib(basename)
                if not src:
                    raise SystemExit(f"FAIL: could not locate dependency {dep} required by {target}")
                if ensure_copied(src, basename):
                    changed = True
                subprocess.check_call(["install_name_tool", "-change", dep, install_prefix + basename, target])
                changed = True
            elif dep.startswith(("@rpath/", "@loader_path/")):
                dst = os.path.join(fw, basename)
                if not os.path.exists(dst):
                    src = find_brew_dylib(basename)
                    if not src:
                        raise SystemExit(f"FAIL: could not locate {dep} required by {target}")
                    ensure_copied(src, basename)
                    changed = True
                subprocess.check_call(["install_name_tool", "-change", dep, install_prefix + basename, target])
                changed = True

        for rpath in otool_rpaths(target):
            if rpath.startswith(("/opt/homebrew", "/usr/local")):
                subprocess.check_call(["install_name_tool", "-delete_rpath", rpath, target])
                changed = True

    if not changed:
        break
else:
    raise SystemExit("FAIL: dylib dependency rewrite did not converge")
PY

# Modifying Mach-O load commands invalidates existing signatures; Apple Silicon requires
# valid (at least ad-hoc) signatures on every dylib and on the app bundle.
identity="${APPLE_SIGNING_IDENTITY:--}"
for dylib in "$fw"/*.dylib; do
  codesign --force --sign "$identity" "$dylib"
done
codesign --force --deep --sign "$identity" "$app"

count="$(find "$fw" -maxdepth 1 -type f -name '*.dylib' | wc -l | tr -d ' ')"
echo "Bundled $count dylibs into $fw"
