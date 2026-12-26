#!/usr/bin/env python3
"""Packages of Hollow Star OS (.hspkg): programs, sound themes and fonts in one file.

  hspkg.py pack <out.hspkg> <manifest.txt> <file>=<path on Hollow Star> ...
  hspkg.py list <package.hspkg>
  hspkg.py verify <package.hspkg>

The manifest has `key=value` lines: name, version, author, arch (any, x86, x86_64), description,
and any number of `needs=` and `permissions=`. `pack` adds a `file=<size> <sha256> <path>` line
for each file. Paths must be below /user/apps/, /user/sounds/, /user/Fonts/,
/user/linux/ (files for programs made for Linux),
/system/Library/Extensions/ (drivers: <Name>.dkex/Info and <Name>.dkex/exec), /system/bin/
(programs for the command line) or /system/etc/ (their settings). The format is
described in fs/src/package.rs.

If this computer has a private key (tools/sign.py), `pack` signs the package and the drivers in it.
Without a signature the Packages program warns, and drivers do not start.
"""

import hashlib
import re
import struct
import sys

import sign

MAGIC = b"HSPKG\0\x01\0"
PLACES = ("/user/apps/", "/user/sounds/", "/user/Fonts/", "/user/tray/", "/user/linux/",
          "/system/Library/Extensions/", "/system/bin/", "/system/etc/", "/system/tray/")
NAME = re.compile(r"^[A-Za-z0-9_\-][A-Za-z0-9_.\-]{0,39}$")
# VFS_MAX_PATH of delta-abi. Only the Linux layer uses longer ones.
LONGEST_PATH = 64
EXTENSIONS = "/system/Library/Extensions/"


def allowed(path):
    place = next((p for p in PLACES if path.startswith(p)), None)
    if place is None or len(path) > 200:
        return False
    parts = path[len(place):].split("/")
    return all(part not in ("", ".", "..") and "\\" not in part for part in parts)


def fail(message):
    sys.exit(f"hspkg: {message}")


def driver_signatures(files, seed):
    """Signatures of the drivers in `files` (path and contents), as more files of that kind."""
    found = dict(files)
    for path in found:
        bundle, _, name = path.removeprefix(EXTENSIONS).partition("/")
        folder = f"{EXTENSIONS}{bundle}/"
        if not path.startswith(EXTENSIONS) or name != "exec" or f"{folder}Signature" in found:
            continue
        text = sign.driver_text(bundle, found.get(f"{folder}Info", b""), found[path])
        yield f"{folder}Signature", sign.sign_text("driver", text, seed)


def pack(out, manifest_file, pairs):
    with open(manifest_file, encoding="utf-8") as f:
        lines = [l.rstrip("\n") for l in f if l.strip() and not l.lstrip().startswith("#")]
    keys = dict(l.split("=", 1) for l in lines if "=" in l)
    if "file" in keys or "signature" in keys:
        fail("the manifest must not have file= or signature= lines; pack adds them")
    if not NAME.match(keys.get("name", "")):
        fail("name= must be letters, digits, '-', '_' or '.', at most 40")
    if not keys.get("version"):
        fail("version= is missing")
    if keys.get("arch", "any") not in ("any", "x86", "x86_64"):
        fail("arch= must be any, x86 or x86_64")
    # The files of an update are signed together, with the list of their digests.
    seed = None if PLACES == ("/system/",) else sign.read_key()
    files = []
    for pair in pairs:
        source, _, path = pair.partition("=")
        if not allowed(path):
            fail(f"{path}: files may only go below {', '.join(PLACES)}")
        if len(path.encode()) > LONGEST_PATH and not path.startswith("/user/linux/"):
            fail(f"{path}: the system takes at most {LONGEST_PATH} bytes")
        if path != path.strip():
            fail(f"{path}: no spaces at the ends")
        with open(source, "rb") as f:
            files.append((path, f.read()))
    if not files:
        fail("a package needs at least one file")
    if seed:
        files += list(driver_signatures(files, seed))
    for path, data in files:
        lines.append(f"file={len(data)} {hashlib.sha256(data).hexdigest()} {path}")
    manifest = ("\n".join(lines) + "\n").encode()
    if seed:
        manifest = sign.sign_text("package", manifest, seed)
    with open(out, "wb") as f:
        f.write(MAGIC + struct.pack("<I", len(manifest)) + manifest)
        f.writelines(data for _, data in files)
    signed = "signed" if seed else "not signed"
    print(f"{out}: {len(files)} files, {sum(len(data) for _, data in files)} bytes, {signed}")


def read(package):
    with open(package, "rb") as f:
        data = f.read()
    if data[:8] != MAGIC:
        fail(f"{package}: not a package")
    (length,) = struct.unpack("<I", data[8:12])
    manifest = data[12:12 + length].decode()
    return manifest, data[12 + length:]


def files(manifest):
    for line in manifest.splitlines():
        key, _, value = line.partition("=")
        if key.strip() == "file":
            size, digest, path = value.strip().split(" ", 2)
            yield int(size), digest, path


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    command, package = sys.argv[1], sys.argv[2]
    if command == "pack" and package == "--system" and len(sys.argv) >= 5:
        # For ./delta.sh: only the Update program takes files for all of /system.
        global PLACES
        PLACES = ("/system/",)
        pack(sys.argv[3], sys.argv[4], sys.argv[5:])
    elif command == "pack" and len(sys.argv) >= 4:
        pack(package, sys.argv[3], sys.argv[4:])
    elif command == "list":
        manifest, _ = read(package)
        print(manifest, end="")
    elif command == "verify":
        manifest, contents = read(package)
        offset = 0
        for size, digest, path in files(manifest):
            if not allowed(path):
                fail(f"{path}: not allowed")
            if hashlib.sha256(contents[offset:offset + size]).hexdigest() != digest:
                fail(f"{path}: wrong SHA-256")
            offset += size
        if offset != len(contents):
            fail("the package has the wrong length")
        print(f"{package}: OK")
        if "signature" in dict(l.split("=", 1) for l in manifest.splitlines() if "=" in l):
            sign.verify(package)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
