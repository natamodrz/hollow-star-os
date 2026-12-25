#!/usr/bin/env python3
"""Downloads packages of Debian and what they need on top of a small system.

  debian-fetch.py <rootfs.tar.gz> <folder> <package>...

The index of the packages is checked with the keys of Debian in <rootfs.tar.gz> (`gpgv`), and each
package with the SHA-256 of the index. Nothing in the packages is run. The folder gets the `.deb`
files and `index`, which has the entry of each one. Files that are there already are kept.
"""

import hashlib
import lzma
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

SERVER = "https://deb.debian.org/debian/"
SUITE = "trixie"
KEYS = "usr/share/keyrings/debian-archive-keyring"


def get(name):
    request = urllib.request.Request(SERVER + name, headers={"User-Agent": "curl/8"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def checked(data, sha256, name):
    if hashlib.sha256(data).hexdigest() != sha256:
        sys.exit(f"wrong SHA-256: {name}")
    return data


def signed(text, keys):
    """The part of `InRelease` that the keys have signed."""
    with tempfile.TemporaryDirectory() as folder:
        ring, release, out = (os.path.join(folder, n) for n in ("ring.gpg", "release", "out"))
        for path, data in ((ring, keys), (release, text)):
            with open(path, "wb") as f:
                f.write(data)
        # Exit code 0 also if one of several keys is not known here.
        done = subprocess.run(["gpgv", "--keyring", ring, "--output", out, release],
                              capture_output=True, check=False)
        if done.returncode != 0 or not os.path.exists(out):
            sys.exit("the index is not signed by Debian:\n" + done.stderr.decode())
        with open(out, encoding="utf-8") as f:
            return f.read()


def entries(text):
    found = {}
    for block in text.split("\n\n"):
        fields = dict(line.split(": ", 1) for line in block.split("\n")
                      if line[:1] not in ("", " ", "\t") and ": " in line)
        if "Package" in fields:
            found[fields["Package"]] = (fields, block.strip("\n"))
    return found


def needed(wanted, packages, have):
    """`wanted` and what they depend on, without what is there."""
    offered = {}
    for name, (fields, _) in packages.items():
        for other in fields.get("Provides", "").split(","):
            offered.setdefault(other.strip().split(" ")[0], []).append(name)
    need, todo = [], list(wanted)
    there = lambda name: name in have or name in need
    while todo:
        name = todo.pop(0)
        if name not in packages:
            others = offered.get(name) or sys.exit(f"no such package: {name}")
            if any(there(other) for other in others):
                continue
            name = others[0]
        if there(name):
            continue
        need.append(name)
        fields = packages[name][0]
        for group in (fields.get("Pre-Depends", "") + "," + fields.get("Depends", "")).split(","):
            choices = [re.sub(r"[ (:].*", "", c.strip()) for c in group.split("|") if c.strip()]
            if choices and not any(there(choice) for choice in choices):
                todo.append(choices[0])
    return need


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    rootfs, folder, wanted = sys.argv[1], sys.argv[2], sys.argv[3:]
    keys, status = None, None
    with tarfile.open(rootfs) as tar:
        for member in tar:
            name = member.name.removeprefix("./")
            if name in (KEYS + ".gpg", KEYS + ".pgp") and member.isreg():
                keys = tar.extractfile(member).read()
            elif name == "var/lib/dpkg/status":
                status = tar.extractfile(member).read().decode()
    release = signed(get(f"dists/{SUITE}/InRelease"), keys)
    index = "main/binary-amd64/Packages.xz"
    sums = release.split("SHA256:", 1)[1]
    sha256 = re.search(rf"^ (\w{{64}}) +\d+ {re.escape(index)}$", sums, re.M)[1]
    data = checked(get(f"dists/{SUITE}/{index}"), sha256, index)
    packages = entries(lzma.decompress(data).decode())
    need = needed(wanted, packages, entries(status))
    os.makedirs(folder, exist_ok=True)
    total = 0
    for name in need:
        fields = packages[name][0]
        path = os.path.join(folder, name + ".deb")
        if os.path.exists(path):
            with open(path, "rb") as f:
                if hashlib.sha256(f.read()).hexdigest() == fields["SHA256"]:
                    continue
        data = checked(get(fields["Filename"]), fields["SHA256"], name)
        with open(path + ".part", "wb") as f:
            f.write(data)
        os.replace(path + ".part", path)
        total += len(data)
    with open(os.path.join(folder, "index"), "w", encoding="utf-8") as f:
        f.write("\n\n".join(packages[name][1] for name in need) + "\n")
    print(f"{len(need)} packages, {total} bytes downloaded")


if __name__ == "__main__":
    main()
