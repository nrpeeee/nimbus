#!/usr/bin/env python3
"""Write the Android release keystore and keystore.properties from environment variables (for CI).

Usage: android-signing-from-env.py <keystore to write> <keystore.properties to write>
Reads KEYSTORE_BASE64, KEYSTORE_PASSWORD, KEY_ALIAS and KEY_PASSWORD. Prints no values.
"""
import base64
import binascii
import os
import sys


def env(name: str) -> str:
    value = os.environ.get(name, "").strip("\r\n")
    if not value:
        sys.exit(f"{name} is empty: add the matching ANDROID_* repository secret")
    return value


def escape(value: str) -> str:
    """A java.util.Properties value: backslashes, leading spaces and non-ASCII characters need escaping."""
    out = value.replace("\\", "\\\\")
    if out[0] in " \t\f":
        out = "\\" + out
    utf16 = out.encode("utf-16-be")
    units = (int.from_bytes(utf16[i : i + 2], "big") for i in range(0, len(utf16), 2))
    return "".join(chr(u) if u < 128 else f"\\u{u:04x}" for u in units)


def write_private(path: str, data: bytes) -> None:
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "wb") as f:
        f.write(data)


def main() -> None:
    keystore, properties = os.path.abspath(sys.argv[1]), sys.argv[2]
    try:
        data = base64.b64decode("".join(env("KEYSTORE_BASE64").split()), validate=True)
    except binascii.Error:
        sys.exit("KEYSTORE_BASE64 is not valid base64")
    values = {
        "storeFile": keystore.replace(os.sep, "/"),
        "storePassword": env("KEYSTORE_PASSWORD"),
        "keyAlias": env("KEY_ALIAS"),
        "keyPassword": env("KEY_PASSWORD"),
    }
    write_private(keystore, data)
    write_private(properties, "".join(f"{k}={escape(v)}\n" for k, v in values.items()).encode("ascii"))
    print("wrote the keystore and keystore.properties")


if __name__ == "__main__":
    main()
