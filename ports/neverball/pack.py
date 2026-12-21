#!/usr/bin/env python3
"""Makes data.pack of Neverball from its folder `data`. The format is in fs_hollowstar.c.

  pack.py <folder> <data.pack>
"""

import os
import struct
import sys
import zlib


def main(folder, out):
    files = {}
    for where, _, names in os.walk(folder):
        for name in names:
            path = os.path.join(where, name)
            files[os.path.relpath(path, folder).replace(os.sep, "/").encode()] = path
    order = sorted(files)
    start = 16 + 16 * len(order) + sum(len(name) + 1 for name in order)
    entries, parts, name_at = [], [], 0
    for name in order:
        with open(files[name], "rb") as f:
            data = f.read()
        packed = zlib.compress(data, 9)
        # Pictures and music are compressed already, and music is read little by little.
        if len(packed) > len(data) * 9 // 10:
            packed = data
        entries.append(struct.pack("<4I", name_at, start, len(packed), len(data)))
        parts.append(packed)
        start += len(packed)
        name_at += len(name) + 1
    with open(out, "wb") as f:
        f.write(b"NBPACK1\n" + struct.pack("<2I", len(order), name_at))
        f.write(b"".join(entries) + b"".join(name + b"\0" for name in order) + b"".join(parts))
    print(f"{out}: {len(order)} files, {start} bytes")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
