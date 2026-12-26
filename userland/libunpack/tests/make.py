#!/usr/bin/env python3
"""Makes the archives for src/tests.rs: the same files as plain tar, gzip (two files behind each
other), and xz (two blocks with different checksums cannot be in one file, so three of them)."""

import gzip
import io
import lzma
import os
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))


def mixed(length):
    """Words in no order, so that all kinds of codes are used. src/tests.rs makes the same."""
    words = [b"star", b"kernel ", b"delta", b"\n", b"a", b"server of files ", b"\0\0\0\0\0\0\0\0"]
    out, number = bytearray(), 1
    while len(out) < length:
        number = (number * 1103515245 + 12345) & 0x7FFFFFFF
        out += words[(number >> 16) % 7]
        if number >> 8 & 31 == 0:
            out += bytes([number >> 16 & 255])
    return bytes(out[:length])


def archive(form):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=form) as tar:
        def add(name, kind=tarfile.REGTYPE, data=b"", target=""):
            member = tarfile.TarInfo(name)
            member.type, member.size, member.linkname, member.mode = kind, len(data), target, 0o755
            tar.addfile(member, io.BytesIO(data))

        add("./etc", tarfile.DIRTYPE)
        add("./etc/issue", data=b"Hollow Star\n")
        add("./empty")
        add("./etc/link", tarfile.SYMTYPE, target="../" + "long/" * 30 + "target")
        add("./etc/same", tarfile.LNKTYPE, target="./etc/issue")
        add("./dev/zero", tarfile.CHRTYPE)
        add("./" + "folder/" * 30 + "za\u017c\u00f3\u0142\u0107", data=mixed(1000))
        add("./mixed", data=mixed(300_000))
    return out.getvalue()


def write(name, data):
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)


pax, gnu = archive(tarfile.PAX_FORMAT), archive(tarfile.GNU_FORMAT)
half = len(gnu) // 2
write("sample.tar.gz", gzip.compress(gnu[:half], 9, mtime=0) + gzip.compress(gnu[half:], 1, mtime=0))
write("sample.tar.xz", lzma.compress(pax, check=lzma.CHECK_CRC64))
for name, check, data in [("crc32", lzma.CHECK_CRC32, os.urandom(0)),
                          ("sha256", lzma.CHECK_SHA256, mixed(70_000)),
                          ("stored", lzma.CHECK_CRC32, bytes(range(256)) * 2)]:
    filters = [{"id": lzma.FILTER_LZMA2, "preset": 1, "lc": 0, "lp": 2, "pb": 1}]
    write(f"{name}.xz", lzma.compress(data, check=check, filters=filters))
