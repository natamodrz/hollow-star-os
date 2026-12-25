#!/usr/bin/env python3
"""Makes a package from the files of a Linux system, for programs made for Linux on Hollow Star OS.

  linux-package.py <out.hspkg> <rootfs.tar.gz> <linux> <libs> [version]

<rootfs.tar.gz> is a small Debian system for amd64, for example the one of the Docker image
debian:trixie-slim (debuerreotype/docker-debian-artifacts). <linux> is the program of
lin-compat/, <libs> is the folder of tools/linux-libs.sh. The files go to /user/linux. Symbolic
links become small files that lin-compat/src/names.c follows.
"""

import os
import posixpath
import sys
import tarfile
import tempfile

import hspkg

ROOT = "/user/linux/"
MARK = b"\x7fSYMLINK\n"
# Ours are used instead of these.
OURS = ("dev", "proc", "sys", "tmp")
LIBRARIES = ("libEGL.so.1", "libGLESv2.so.2", "libOpenCL.so.1")
# apt cannot give up the rights of user 0 here, and every file is written safely anyway.
ADDED = {
    "etc/apt/apt.conf.d/99hollow-star": b'APT::Sandbox::User "root";\n',
    "etc/dpkg/dpkg.cfg.d/99hollow-star": b"force-unsafe-io\n",
    # Its Bash shows this in front of the prompt.
    "etc/debian_chroot": b"Debian\n",
}


def main():
    if len(sys.argv) not in (5, 6):
        sys.exit(__doc__)
    out, rootfs, linux, libs = sys.argv[1:5]
    version = sys.argv[5] if len(sys.argv) == 6 else "13"
    files, folders = dict(ADDED), set()
    with tarfile.open(rootfs) as tar:
        for member in tar:
            name = posixpath.normpath(member.name)
            if name == "." or name.startswith(("/", "../")) or name.split("/")[0] in OURS:
                continue
            if member.isdir():
                folders.add(name)
            elif member.issym():
                files[name] = MARK + member.linkname.encode()
            elif member.isreg() or member.islnk():
                files[name] = tar.extractfile(member).read()
    for name in LIBRARIES:
        with open(os.path.join(libs, name), "rb") as f:
            files[f"usr/local/lib/x86_64-linux-gnu/{name}"] = f.read()
    used = {parent for name in files for parent in parents(name)}
    used |= {parent for name in folders for parent in parents(name)}
    with tempfile.TemporaryDirectory() as temporary:
        manifest = os.path.join(temporary, "manifest")
        with open(manifest, "w", encoding="utf-8") as f:
            f.write(f"name=lin-compat\nversion={version}\nauthor=Debian, Hollow Star OS\n"
                    "arch=x86_64\ndescription=lin-compat: runs text programs made for Linux, with Debian\n")
            for folder in sorted(folders - used):
                f.write(f"folder={ROOT}{folder}\n")
        pairs = {"/system/bin/linux": linux}
        for number, (name, data) in enumerate(files.items()):
            path = os.path.join(temporary, str(number))
            with open(path, "wb") as f:
                f.write(data)
            pairs[ROOT + name] = path
        # Sorted, as the package manager wants it for many files.
        order = sorted(pairs, key=str.encode)
        hspkg.pack(out, manifest, [f"{pairs[path]}={path}" for path in order])


def parents(name):
    while "/" in name:
        name = name.rsplit("/", 1)[0]
        yield name


if __name__ == "__main__":
    main()
