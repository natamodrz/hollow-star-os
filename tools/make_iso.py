#!/usr/bin/env python3
"""Makes a CD or DVD image (.iso) that starts on PCs with a BIOS or UEFI.

    tools/make_iso.py <out.iso> <GRUB folder> <file>=</path>...

The GRUB folder comes from `tools/make_grub.sh`: `eltorito.img` starts from the disc with a BIOS,
`BOOTX64.EFI` and `BOOTIA32.EFI` with UEFI. The files are ISO 9660 with Rock Ridge names, so
GRUB and the system see `/hollow-star/kernel-x86.elf` as written.

`tools/make_iso.py --test` checks the image format without a disc.
"""

import struct
import sys

SECTOR = 2048
# A fixed date makes the same files give the same image.
DATE = bytes([126, 12, 5, 0, 0, 0, 0])  # 2026-12-05, years since 1900
LONG_DATE = b"2026120500000000\0"
VOLUME = "HOLLOW_STAR_OS"


def both16(value):
    return struct.pack("<H", value) + struct.pack(">H", value)


def both32(value):
    return struct.pack("<I", value) + struct.pack(">I", value)


def sectors(size):
    return max(1, -(-size // SECTOR))


def padded(text, length, fill=b" "):
    data = text.encode() if isinstance(text, str) else text
    return data[:length] + fill * (length - len(data[:length]))


# --- FAT12 image with the UEFI boot loaders --------------------------------------------------

def fat12(files):
    """A FAT12 file system with `files` ({"EFI/BOOT/BOOTX64.EFI": bytes}) for El Torito."""
    cluster_sectors, cluster = 4, 4 * 512
    total = sum(-(-len(data) // cluster) for data in files.values()) + 8
    clusters = total + 16
    assert clusters < 4085, "too big for FAT12"
    fat_sectors = -(-((clusters + 2) * 3 // 2 + 1) // 512)
    root_entries = 64
    data_start = 1 + 2 * fat_sectors + root_entries * 32 // 512
    size = data_start + clusters * cluster_sectors
    image = bytearray(size * 512)
    boot = bytearray(512)
    boot[0:3] = b"\xEB\x3C\x90"
    boot[3:11] = b"HSOS    "
    boot[11:36] = struct.pack("<HBHBHHBHHHII", 512, cluster_sectors, 1, 2, root_entries,
                              size if size < 65536 else 0, 0xF8, fat_sectors, 32, 64, 0,
                              size if size >= 65536 else 0)
    boot[36:62] = struct.pack("<BBBI", 0x80, 0, 0x29, 0x48535453) + padded("EFI", 11) + padded("FAT12", 8)
    boot[510:512] = b"\x55\xAA"
    image[0:512] = boot
    fat = [0xFF8, 0xFFF] + [0] * clusters
    next_cluster = [2]

    def allocate(data):
        count = max(1, -(-len(data) // cluster))
        first = next_cluster[0]
        for i in range(count):
            fat[first + i] = first + i + 1 if i + 1 < count else 0xFFF
        at = (data_start + (first - 2) * cluster_sectors) * 512
        image[at:at + len(data)] = data
        next_cluster[0] += count
        return first

    def entry(name, attributes, first, size):
        base, _, extension = name.partition(".")
        return padded(base.upper(), 8) + padded(extension.upper(), 3) + struct.pack(
            "<BBBHHHHHHHI", attributes, 0, 0, 0, 0x5985, 0x5985, 0, 0, 0x5985, first, size)

    def directory(path, parent):
        """Writes the directory `path` and returns its first cluster (0 for the root)."""
        names = sorted({p[len(path):].split("/")[0] for p in files if p.startswith(path)})
        # Children need the cluster of their parent for "..".
        first = allocate(bytes(cluster)) if path else 0
        records = [entry(".", 0x10, first, 0), entry("..", 0x10, parent, 0)] if path else []
        for name in names:
            full = path + name
            if full in files:
                records.append(entry(name, 0x20, allocate(files[full]), len(files[full])))
            else:
                records.append(entry(name, 0x10, directory(full + "/", first), 0))
        data = b"".join(records)
        start = data_start + (first - 2) * cluster_sectors if path else 1 + 2 * fat_sectors
        image[start * 512:start * 512 + len(data)] = data
        return first

    directory("", 0)
    table = bytearray(fat_sectors * 512)
    for i, value in enumerate(fat):
        at = i * 3 // 2
        if i % 2 == 0:
            table[at] = value & 0xFF
            table[at + 1] = (table[at + 1] & 0xF0) | (value >> 8)
        else:
            table[at] = (table[at] & 0x0F) | ((value & 0xF) << 4)
            table[at + 1] = value >> 4
    for copy in range(2):
        at = (1 + copy * fat_sectors) * 512
        image[at:at + len(table)] = table
    return bytes(image)


# --- ISO 9660 -------------------------------------------------------------------------------

class Node:
    def __init__(self, name, data=None):
        self.name, self.data, self.children = name, data, {}
        self.lba, self.size, self.number, self.parent = 0, 0, 0, None

    def is_dir(self):
        return self.data is None


def iso_name(node):
    """The plain ISO 9660 name; Rock Ridge keeps the real one."""
    def clean(text, length):
        return "".join(c if c.isalnum() else "_" for c in text.upper())[:length]

    if node.is_dir():
        return clean(node.name, 31).encode()
    stem, dot, extension = node.name.rpartition(".")
    if not dot:
        return f"{clean(node.name, 29)};1".encode()
    return f"{clean(stem, 26)}.{clean(extension, 3)};1".encode()


def record(lba, size, directory, name, system_use=b""):
    length = 33 + len(name) + (len(name) + 1) % 2
    body = struct.pack("<BB", length + len(system_use), 0) + both32(lba) + both32(size) + DATE
    body += bytes([2 if directory else 0, 0, 0]) + both16(1) + bytes([len(name)]) + name
    body += bytes((len(name) + 1) % 2) + system_use
    assert len(body) == length + len(system_use) and len(body) < 256
    return body


def rock_ridge_name(name):
    data = name.encode()
    return b"NM" + bytes([5 + len(data), 1, 0]) + data


# Tells GRUB and Linux that the names are in Rock Ridge entries.
SHARING = b"SP\x07\x01\xBE\xEF\x00"
EXTENSION = (b"ER" + bytes([8 + 10 + 0 + 0, 1, 10, 0, 0, 1]) + b"RRIP_1991A")


def directory_records(node):
    """The records of a directory, each sector filled with whole records only."""
    parent = node.parent or node
    own = SHARING + EXTENSION if node.parent is None else b""
    records = [record(node.lba, node.size, True, b"\0", own),
               record(parent.lba, parent.size, True, b"\1")]
    for child in sorted(node.children.values(), key=lambda c: iso_name(c)):
        size = child.size if child.is_dir() else len(child.data)
        records.append(record(child.lba, size, child.is_dir(), iso_name(child),
                              rock_ridge_name(child.name)))
    data = bytearray()
    for item in records:
        if len(data) % SECTOR + len(item) > SECTOR:
            data += bytes(SECTOR - len(data) % SECTOR)
        data += item
    return bytes(data)


def make_iso(files, eltorito, efi):
    """`files`: {"/hollow-star/grub.cfg": bytes}. Returns the image."""
    root = Node("")
    for path, data in files.items():
        node = root
        parts = path.strip("/").split("/")
        for part in parts[:-1]:
            node = node.children.setdefault(part, Node(part))
        node.children[parts[-1]] = Node(parts[-1], data)
    boot = root.children.setdefault("hollow-star", Node("hollow-star"))
    boot.children["boot.cat"] = Node("boot.cat", bytes(SECTOR))
    boot.children["eltorito.img"] = Node("eltorito.img", bytearray(eltorito))
    boot.children["efi.img"] = Node("efi.img", efi)

    directories, queue = [], [root]
    while queue:
        node = queue.pop(0)
        node.number = len(directories) + 1
        directories.append(node)
        for child in sorted(node.children.values(), key=lambda c: iso_name(c)):
            child.parent = node
            if child.is_dir():
                queue.append(child)

    # Sizes of directories do not depend on addresses, so they can be found first.
    for node in directories:
        node.size = sectors(len(directory_records(node))) * SECTOR
    path_table_sectors = 1
    lba = 19 + 2 * path_table_sectors
    for node in directories:
        node.lba, lba = lba, lba + node.size // SECTOR
    every_file = [c for d in directories for c in d.children.values() if not c.is_dir()]
    for node in every_file:
        node.lba, lba = lba, lba + sectors(len(node.data))
    total = lba

    # El Torito: the boot information table lets GRUB find the rest of `eltorito.img`.
    image_node = boot.children["eltorito.img"]
    data = image_node.data
    data += bytes(-len(data) % 4)
    checksum = sum(struct.unpack_from("<I", data, at)[0] for at in range(64, len(data), 4))
    data[8:24] = struct.pack("<IIII", 16, image_node.lba, len(data), checksum & 0xFFFFFFFF)
    image_node.data = bytes(data)

    efi_node = boot.children["efi.img"]
    validation = bytearray(struct.pack("<BBH", 1, 0, 0) + padded("HOLLOW STAR OS", 24, b"\0")
                           + b"\0\0\x55\xAA")
    struct.pack_into("<H", validation, 28, -sum(struct.unpack("<16H", validation)) & 0xFFFF)
    catalog = bytes(validation)
    catalog += struct.pack("<BBHBBHI", 0x88, 0, 0, 0, 0, 4, image_node.lba) + bytes(20)
    catalog += struct.pack("<BBH", 0x91, 0xEF, 1) + bytes(28)
    catalog += struct.pack("<BBHBBHI", 0x88, 0, 0, 0, 0, len(efi) // 512, efi_node.lba) + bytes(20)
    boot.children["boot.cat"].data = catalog + bytes(SECTOR - len(catalog))

    out = bytearray(total * SECTOR)

    def put(lba, data):
        out[lba * SECTOR:lba * SECTOR + len(data)] = data

    table_l, table_m = bytearray(), bytearray()
    for node in directories:
        name = b"\0" if node.parent is None else iso_name(node)
        parent = (node.parent or node).number
        for table, order in ((table_l, "<"), (table_m, ">")):
            table += bytes([len(name), 0]) + struct.pack(order + "IH", node.lba, parent) + name
            table += bytes(len(name) % 2)
    assert len(table_l) <= path_table_sectors * SECTOR

    primary = bytearray(SECTOR)
    primary[0:8] = b"\x01CD001\x01\x00"
    primary[8:40] = padded("", 32)
    primary[40:72] = padded(VOLUME, 32)
    primary[80:88] = both32(total)
    primary[120:124] = both16(1)
    primary[124:128] = both16(1)
    primary[128:132] = both16(SECTOR)
    primary[132:140] = both32(len(table_l))
    primary[140:144] = struct.pack("<I", 19)
    primary[148:152] = struct.pack(">I", 19 + path_table_sectors)
    primary[156:190] = record(root.lba, root.size, True, b"\0")
    primary[190:813] = padded("", 623)
    primary[318:446] = padded("HOLLOW STAR OS", 128)
    primary[574:702] = padded("TOOLS/MAKE_ISO.PY", 128)
    for at in (813, 830, 864):
        primary[at:at + 17] = LONG_DATE
    primary[847:864] = b"0" * 16 + b"\0"
    primary[881] = 1
    put(16, primary)

    torito = bytearray(SECTOR)
    torito[0:7] = b"\x00CD001\x01"
    torito[7:39] = padded("EL TORITO SPECIFICATION", 32, b"\0")
    struct.pack_into("<I", torito, 71, boot.children["boot.cat"].lba)
    put(17, torito)
    put(18, b"\xFFCD001\x01")
    put(19, table_l)
    put(19 + path_table_sectors, table_m)
    for node in directories:
        put(node.lba, directory_records(node))
    for node in every_file:
        put(node.lba, node.data)
    return bytes(out)


def test():
    efi = fat12({"EFI/BOOT/BOOTX64.EFI": b"x" * 5000, "EFI/BOOT/BOOTIA32.EFI": b"y" * 3})
    assert efi[510:512] == b"\x55\xAA" and len(efi) % 512 == 0
    image = make_iso({"/hollow-star/grub.cfg": b"menu", "/a/b/c.txt": b"hello"},
                     bytes(4096), efi)
    assert image[16 * SECTOR + 1:16 * SECTOR + 6] == b"CD001"
    assert image[17 * SECTOR + 7:17 * SECTOR + 30] == b"EL TORITO SPECIFICATION"
    catalog = struct.unpack_from("<I", image, 17 * SECTOR + 71)[0] * SECTOR
    assert sum(struct.unpack_from("<16H", image, catalog)) & 0xFFFF == 0
    assert image[catalog + 32] == 0x88 and image[catalog + 65] == 0xEF
    assert b"NM\x0d\x01\x00grub.cfg" in image and b"hello" in image
    print("make_iso: all tests passed")


def main():
    if sys.argv[1:] == ["--test"]:
        return test()
    if len(sys.argv) < 3:
        sys.exit(__doc__.splitlines()[2])
    out, grub = sys.argv[1], sys.argv[2]

    def read(path):
        with open(path, "rb") as file:
            return file.read()

    loaders = {f"EFI/BOOT/{name}": read(f"{grub}/{name}") for name in ("BOOTX64.EFI", "BOOTIA32.EFI")}
    files = {}
    for argument in sys.argv[3:]:
        source, _, target = argument.partition("=")
        files[target] = read(source)
    for name, data in loaders.items():
        files["/" + name] = data
    image = make_iso(files, read(f"{grub}/eltorito.img"), fat12(loaders))
    with open(out, "wb") as file:
        file.write(image)
    print(f"{out}: {len(image) // (1024 * 1024)} MiB")


if __name__ == "__main__":
    main()
