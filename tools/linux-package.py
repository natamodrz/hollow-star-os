#!/usr/bin/env python3
"""Makes a package from the files of a Linux system, for programs made for Linux on Hollow Star OS.

  linux-package.py <out.hspkg> <rootfs.tar.gz> <linux> <libs> [version] [packages]

<rootfs.tar.gz> is a small Debian system for amd64, for example the one of the Docker image
debian:trixie-slim (debuerreotype/docker-debian-artifacts). <linux> is the program of
lin-compat/, <libs> is the folder of tools/linux-libs.sh. The files go to /user/linux. Symbolic
links become small files that lin-compat/src/names.c follows. Once apt has changed the system, a
newer version of the package replaces only OWN (`kept=` in fs/src/package.rs). [packages] is a folder of
tools/debian-fetch.py: its packages are installed as dpkg would do it, but nothing in them is run.
"""

import hashlib
import io
import os
import posixpath
import sys
import tarfile
import tempfile

import hspkg

DPKG = "var/lib/dpkg/"
# The small system of Debian leaves these out too.
LEFT_OUT = ("usr/share/doc/", "usr/share/man/", "usr/share/locale/", "usr/share/lintian/",
            "usr/share/bug/")

# Settings for containers. Without the cache that they turn off, every start of apt takes long.
DOCKER = "etc/apt/apt.conf.d/docker-"
# What is not from Debian: folders and beginnings of names.
OWN = ("usr/local/", "etc/apt/apt.conf.d/docker-", "etc/apt/apt.conf.d/99", "etc/dpkg/dpkg.cfg.d/99",
       "etc/debian_chroot")
FULL = rb"""#!/bin/sh
# Hollow Star OS: adds to the small Debian what other ones have too: manuals, other languages and
# the usual programs. What starts the computer is not among them, as Hollow Star OS does that.
usual="adduser apt-listchanges apt-utils bash-completion bind9-dnsutils bind9-host bzip2
  ca-certificates cpio curl debconf-i18n debian-faq dialog doc-debian file gettext-base gpgv
  groff-base inetutils-telnet iproute2 iputils-ping krb5-locales less libc-l10n locales lsof man-db
  manpages media-types nano ncurses-term netbase netcat-openbsd openssh-client openssl pciutils perl
  procps psmisc python3 readline-common sensible-utils traceroute ucf vim-common vim-tiny wamerican
  wget whiptail xz-utils"
# Tells dpkg to leave out manuals. It does not read names with a dot.
small=/etc/dpkg/dpkg.cfg.d/docker

[ "$(id -u)" = 0 ] || exec sudo sh "$0"
apt-get update || exit
new=$(apt-cache pkgnames | grep -xF "$(printf '%s\n' $usual)")
# `apt-get update` ends well without a network too. The small Debian knows only its own packages.
case "$new" in
  *man-db*) ;;
  *) echo "The packages of Debian cannot be reached. Nothing was changed." >&2; exit 1 ;;
esac
old=$(dpkg-query -W -f '${Package}\n' | sort -u)
auto=$(apt-mark showauto)
[ ! -e $small ] || mv $small $small.off
# Those that are here once more, for their manuals.
if apt-get install --reinstall $new $old; then
  rm -f $small.off
  [ -z "$auto" ] || apt-mark auto $auto > /dev/null
  echo debconf debconf/frontend select Dialog | debconf-set-selections
else
  code=$?
  [ ! -e $small.off ] || mv $small.off $small
  exit $code
fi
"""

ROOT = "/user/linux/"
MARK = b"\x7fSYMLINK\n"
# Ours are used instead of these.
OURS = ("dev", "proc", "sys", "tmp")
LIBRARIES = ("libEGL.so.1", "libGLESv2.so.2", "libOpenCL.so.1", "glx/libGLX.so.0")
# apt cannot give up the rights of user 0 here, and every file is written safely anyway.
ADDED = {
    "etc/apt/apt.conf.d/99hollow-star": b"""APT::Sandbox::User "root";
APT::Keep-Downloaded-Packages "false";
Acquire::Languages "none";
""",
    "etc/dpkg/dpkg.cfg.d/99hollow-star": b"force-unsafe-io\n",
    # Every administrator of the computer may change the Linux system, so nobody has to be asked.
    "usr/local/bin/sudo": b"""#!/bin/sh
# Hollow Star OS: starts a program that sees user 0. The file server decides what it may change.
while [ $# -gt 0 ]; do
  case "$1" in
    -u|-g|-p) shift; [ $# -gt 0 ] && shift ;;
    -i|-s) shift; [ $# -gt 0 ] || set -- /bin/bash ;;
    --) shift; break ;;
    -*) shift ;;
    *=*) export "$1"; shift ;;
    *) break ;;
  esac
done
if [ $# -eq 0 ]; then echo "Usage: sudo [-i] <program> [arguments]" >&2; exit 1; fi
LINUX_USER_0=1 exec "$@"
""",
    "usr/local/sbin/debian-full": FULL,
    # Its Bash shows this in front of the prompt.
    "etc/debian_chroot": b"Debian\n",
}


def main():
    if len(sys.argv) not in (5, 6, 7):
        sys.exit(__doc__)
    out, rootfs, linux, libs = sys.argv[1:5]
    version = sys.argv[5] if len(sys.argv) > 5 else "13"
    files, folders = dict(ADDED), set()
    with tarfile.open(rootfs) as tar:
        unpack(tar, files, folders)
    files = {name: data for name, data in files.items() if not name.startswith(DOCKER)}
    # Nothing that shows windows in a terminal is there, and debconf would say so each time.
    questions = files["var/cache/debconf/config.dat"]
    files["var/cache/debconf/config.dat"] = questions.replace(b"\nValue: Dialog\n",
                                                              b"\nValue: Teletype\n")
    if len(sys.argv) == 7:
        install(sys.argv[6], files, folders)
    for name in LIBRARIES:
        with open(os.path.join(libs, os.path.basename(name)), "rb") as f:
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
            f.write(f"state={ROOT}{DPKG}status\n")
            for path in kept(set(files) | {folder + "/" for folder in folders - used}):
                f.write(f"kept={ROOT}{path}\n")
        pairs = {"/system/bin/linux": linux}
        for number, (name, data) in enumerate(files.items()):
            path = os.path.join(temporary, str(number))
            with open(path, "wb") as f:
                f.write(data)
            pairs[ROOT + name] = path
        # Sorted, as the package manager wants it for many files.
        order = sorted(pairs, key=str.encode)
        hspkg.pack(out, manifest, [f"{pairs[path]}={path}" for path in order])


def kept(paths, folder=""):
    """The fewest files and folders that have all of `paths` in `folder` but OWN."""
    parts = {}
    for path in paths:
        name, slash, _ = path[len(folder):].partition("/")
        parts.setdefault(folder + name + slash, []).append(path)
    for part, inside in sorted(parts.items()):
        if not any(path.startswith(OWN) for path in inside):
            yield part
        elif part.endswith("/") and not part.startswith(OWN):
            yield from kept(inside, part)


def unpack(tar, files, folders):
    """Adds what is in an archive. Returns the names, as dpkg lists them."""
    names = []
    for member in tar:
        name = posixpath.normpath(member.name)
        if name == ".":
            names.append("/.")
        if name == "." or name.startswith(("/", "../")) or name.split("/")[0] in OURS:
            continue
        names.append("/" + name)
        if name.startswith(LEFT_OUT) and not name.endswith("/copyright"):
            continue
        if member.isdir():
            folders.add(name)
        elif member.issym():
            files[name] = MARK + member.linkname.encode()
        elif member.isreg() or member.islnk():
            files[name] = tar.extractfile(member).read()
    return names


def members(path):
    """The two archives in a `.deb`: what dpkg needs to know, and the files."""
    with open(path, "rb") as f:
        data = f.read()
    if not data.startswith(b"!<arch>\n"):
        sys.exit(f"not a package: {path}")
    at, found = 8, {}
    while at + 60 <= len(data):
        name, size = data[at:at + 16].decode().strip().rstrip("/"), int(data[at + 48:at + 58])
        found[name.split(".")[0]] = data[at + 60:at + 60 + size]
        at += 60 + size + size % 2
    return [tarfile.open(fileobj=io.BytesIO(found[name])) for name in ("control", "data")]


def install(folder, files, folders):
    status = files[DPKG + "status"].decode().rstrip("\n") + "\n"
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".deb"):
            continue
        control, data = members(os.path.join(folder, name))
        about = {posixpath.normpath(m.name): control.extractfile(m).read()
                 for m in control if m.isreg()}
        fields = about.pop("control").decode().strip("\n")
        info = name.removesuffix(".deb")
        if "\nMulti-Arch: same" in fields:
            info += ":amd64"
        for kind, text in about.items():
            files[f"{DPKG}info/{info}.{kind}"] = text
        names = unpack(data, files, folders)
        files[f"{DPKG}info/{info}.list"] = ("\n".join(names) + "\n").encode()
        first, rest = fields.split("\n", 1)
        status += f"\n{first}\nStatus: install ok installed\n{rest}\n"
        settings = about.get("conffiles", b"").decode().split()
        if settings:
            sums = [f" {path} {hashlib.md5(files[path[1:]]).hexdigest()}" for path in settings]
            status += "Conffiles:\n" + "\n".join(sums) + "\n"
    files[DPKG + "status"] = status.encode()


def parents(name):
    while "/" in name:
        name = name.rsplit("/", 1)[0]
        yield name


if __name__ == "__main__":
    main()
