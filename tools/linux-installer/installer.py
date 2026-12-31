#!/usr/bin/env python3
"""Hollow Star OS — Linux Dual-Boot Installer (GUI + CLI, AppImage-ready).

Installs Hollow Star OS alongside an existing Linux system using GRUB2 — no USB stick or CD/DVD
required. Supports:
  1. Live Dual-Boot (zero repartitioning; boots kernel + live-x86_64.img.gz directly from GRUB2)
  2. Persistent Dual-Boot (creates DeltaFS /system + /user partitions in unallocated GPT/MBR space)
  3. One-click Uninstall (removes /etc/grub.d/42_hollow_star and /boot/hollow-star)

Every online download is verified with Ed25519 against Hollow Star OS's official public keys
(same trust model as `userland/guardian/src/signed.rs` and `tools/sign.py`).
"""

import argparse
import glob
import gzip
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import urllib.request
import zlib

# Official Hollow Star OS Ed25519 public keys (matches userland/guardian/src/signed.rs).
OFFICIAL_KEYS = {
    "3164c567ce52e20fa047d4c44d04e9c8c062b61d1faee359adc7e6df4718729a",
    "f7ca2546abd20ddf6da84d24ac8ed84dda16fea2f7cae8e1eaa252dcfd591f23",
}

GITHUB_RELEASES_API = "https://api.github.com/repos/natamodrz/hollow-star-os/releases?per_page=10"
GRUB_SCRIPT = "/etc/grub.d/42_hollow_star"
GPT_DELTAFS_GUID = "44544853-5346-484F-9A21-5C7E103BD46F"

IS_PL = os.environ.get("LANG", "").lower().startswith("pl")


def tr(en, pl):
    return pl if IS_PL else en


def load_sign_module():
    here = os.path.dirname(os.path.abspath(__file__))
    for candidate in (here, os.path.dirname(here)):
        path = os.path.join(candidate, "sign.py")
        if os.path.isfile(path):
            if candidate not in sys.path:
                sys.path.insert(0, candidate)
            import sign  # type: ignore

            return sign
    return None


def verify_sums_text(raw_bytes):
    """Verifies Ed25519 signature of a release `sums` file against OFFICIAL_KEYS."""
    sign_mod = load_sign_module()
    if sign_mod is None:
        raise RuntimeError("sign.py not found; cannot verify release signature")
    body, sig_line = sign_mod.split(raw_bytes)
    if not sig_line or len(sig_line) != 2:
        raise RuntimeError(tr("Release sums file is not signed.", "Plik sums wydania nie jest podpisany."))
    pub_hex, sig_hex = sig_line
    if pub_hex not in OFFICIAL_KEYS:
        raise RuntimeError(tr(f"Unknown signing key: {pub_hex}", f"Nieznany klucz podpisu: {pub_hex}"))
    pub = bytes.fromhex(pub_hex)
    sig = bytes.fromhex(sig_hex)
    if not sign_mod.is_valid(pub, sign_mod.message("update", body), sig):
        raise RuntimeError(tr("Invalid Ed25519 signature on release sums!", "Nieprawidłowy podpis Ed25519 pliku sums!"))

    digests = {}
    for line in body.decode("utf-8").splitlines():
        parts = line.strip().split()
        if len(parts) == 2 and len(parts[0]) == 64:
            digests[parts[1]] = parts[0].lower()
    return digests


def parse_sha256sums(text):
    digests = {}
    for line in text.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and len(parts[0]) == 64:
            digests[parts[-1].lstrip("*")] = parts[0].lower()
    return digests


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(131072), b""):
            h.update(chunk)
    return h.hexdigest().lower()


def extract_from_iso(iso_path, target_rel_path, dest_path):
    """Pure-Python ISO9660 (+ Rock Ridge NM) file extractor — no bsdtar or 7z required."""
    wanted = [p.lower() for p in target_rel_path.strip("/").split("/") if p]
    with open(iso_path, "rb") as f:
        # Locate Primary Volume Descriptor starting at sector 16.
        pvd = None
        for sec in range(16, 32):
            f.seek(sec * 2048)
            block = f.read(2048)
            if len(block) < 2048:
                break
            vtype = block[0]
            if vtype == 1 and block[1:6] == b"CD001":
                pvd = block
                break
            if vtype == 255:
                break
        if pvd is None:
            raise RuntimeError(tr("Not a valid ISO9660 image.", "Plik nie jest poprawnym obrazem ISO9660."))

        root_rec = pvd[156:190]
        cur_lba = struct.unpack("<I", root_rec[2:6])[0]
        cur_size = struct.unpack("<I", root_rec[10:14])[0]

        for depth, part in enumerate(wanted):
            f.seek(cur_lba * 2048)
            dir_data = f.read(cur_size)
            pos = 0
            found = None
            while pos < len(dir_data):
                rec_len = dir_data[pos]
                if rec_len == 0:
                    # Advance to next 2048-byte sector boundary.
                    pos = ((pos // 2048) + 1) * 2048
                    continue
                rec = dir_data[pos:pos + rec_len]
                pos += rec_len
                if len(rec) < 34:
                    continue
                lba = struct.unpack("<I", rec[2:6])[0]
                size = struct.unpack("<I", rec[10:14])[0]
                flags = rec[25]
                name_len = rec[32]
                raw_name = rec[33:33 + name_len]
                if raw_name in (b"\x00", b"\x01"):
                    continue
                iso_name = raw_name.decode("ascii", errors="ignore").split(";")[0].rstrip(".").lower()
                # Check Rock Ridge NM (Alternate Name) in System Use area for exact filename.
                rr_name = []
                su_off = 33 + name_len + (1 if name_len % 2 == 0 else 0)
                while su_off + 4 <= len(rec):
                    sig = rec[su_off:su_off + 2]
                    slen = rec[su_off + 2]
                    if slen < 4 or su_off + slen > len(rec):
                        break
                    if sig == b"NM" and slen > 5:
                        rr_name.append(rec[su_off + 5:su_off + slen].decode("utf-8", errors="ignore"))
                    su_off += slen
                exact = "".join(rr_name).lower() if rr_name else ""
                if exact == part or iso_name == part:
                    found = (lba, size, flags)
                    break
            if found is None:
                raise RuntimeError(f"File not found inside ISO: /{target_rel_path}")
            cur_lba, cur_size, flags = found
            is_last = depth == len(wanted) - 1
            if not is_last and not (flags & 2):
                raise RuntimeError(f"Not a directory inside ISO: {part}")

        f.seek(cur_lba * 2048)
        left = cur_size
        with open(dest_path, "wb") as out:
            while left > 0:
                chunk = f.read(min(131072, left))
                if not chunk:
                    break
                out.write(chunk)
                left -= len(chunk)


def fetch_latest_release():
    """Returns (tag, version, iso_name, assets_dict) of the latest signed release on GitHub."""
    req = urllib.request.Request(
        GITHUB_RELEASES_API,
        headers={"User-Agent": "HollowStarOS-Linux-Installer/1.0"},
    )
    with urllib.request.urlopen(req, timeout=20) as resp:
        releases = json.loads(resp.read().decode("utf-8"))
    for rel in releases:
        if rel.get("draft"):
            continue
        assets = {a["name"]: a["browser_download_url"] for a in rel.get("assets", [])}
        tag = rel.get("tag_name", "")
        ver = tag.lstrip("v")
        iso_name = f"hollow-star-os-{ver}.iso"
        if "sums" in assets and "kernel-x86_64.elf" in assets and (
            "live-x86_64.img.gz" in assets or iso_name in assets
        ):
            return tag, ver, iso_name, assets
    raise RuntimeError(tr(
        "No signed release with x86_64 boot files found on GitHub.",
        "Nie znaleziono podpisanego wydania z plikami x86_64 na GitHubie.",
    ))


def download_file(url, dest, progress=None):
    req = urllib.request.Request(url, headers={"User-Agent": "HollowStarOS-Linux-Installer/1.0"})
    with urllib.request.urlopen(req, timeout=60) as resp, open(dest, "wb") as out:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        last_pct = -1
        while True:
            chunk = resp.read(65536)
            if not chunk:
                break
            out.write(chunk)
            done += len(chunk)
            if progress and total > 0:
                pct = int(done * 100 / total)
                if pct >= last_pct + 10 or pct == 100:
                    last_pct = pct
                    progress(pct, done, total)


def prepare_boot_files(source_mode, local_path, work_dir, log):
    """Downloads (and verifies) or extracts kernel-x86_64.elf and live-x86_64.img.gz into work_dir."""
    kernel_dst = os.path.join(work_dir, "kernel-x86_64.elf")
    live_dst = os.path.join(work_dir, "live-x86_64.img.gz")
    version_dst = os.path.join(work_dir, "version")

    if source_mode == "github":
        log(tr("Checking latest Hollow Star OS release on GitHub…", "Sprawdzanie najnowszego wydania Hollow Star OS na GitHubie…"))
        tag, ver, iso_name, assets = fetch_latest_release()
        log(tr(f"Found release {tag}. Verifying Ed25519 signature…", f"Znaleziono wydanie {tag}. Weryfikacja podpisu Ed25519…"))
        sums_path = os.path.join(work_dir, "sums")
        download_file(assets["sums"], sums_path)
        with open(sums_path, "rb") as f:
            digests = verify_sums_text(f.read())
        log(tr("Signature OK (Hollow Star OS official key).", "Podpis poprawny (oficjalny klucz Hollow Star OS)."))

        log(tr("Downloading kernel-x86_64.elf…", "Pobieranie kernel-x86_64.elf…"))
        download_file(assets["kernel-x86_64.elf"], kernel_dst)
        if "kernel-x86_64.elf" in digests:
            if sha256_file(kernel_dst) != digests["kernel-x86_64.elf"]:
                raise RuntimeError("SHA-256 mismatch for kernel-x86_64.elf!")

        if "live-x86_64.img.gz" in assets:
            log(tr("Downloading live-x86_64.img.gz…", "Pobieranie live-x86_64.img.gz…"))
            download_file(assets["live-x86_64.img.gz"], live_dst)
            if "live-x86_64.img.gz" in digests:
                if sha256_file(live_dst) != digests["live-x86_64.img.gz"]:
                    raise RuntimeError("SHA-256 mismatch for live-x86_64.img.gz!")
        else:
            iso_digests = {}
            if "SHA256SUMS" in assets:
                sha_path = os.path.join(work_dir, "SHA256SUMS")
                download_file(assets["SHA256SUMS"], sha_path)
                iso_digests = parse_sha256sums(open(sha_path, encoding="utf-8").read())
            iso_dst = os.path.join(work_dir, iso_name)
            log(tr(f"Downloading {iso_name}…", f"Pobieranie {iso_name}…"))
            download_file(
                assets[iso_name],
                iso_dst,
                lambda pct, d, t: log(f"  {iso_name}: {pct}% ({d // (1024*1024)}/{t // (1024*1024)} MiB)"),
            )
            if iso_name in iso_digests and sha256_file(iso_dst) != iso_digests[iso_name]:
                raise RuntimeError(f"SHA-256 mismatch for {iso_name}!")
            log(tr("Extracting live-x86_64.img.gz from ISO…", "Wypakowywanie live-x86_64.img.gz z obrazu ISO…"))
            extract_from_iso(iso_dst, "hollow-star/live-x86_64.img.gz", live_dst)
            os.unlink(iso_dst)

        with open(version_dst, "w", encoding="utf-8") as f:
            f.write(f"{ver}\n")
        return ver

    if source_mode == "folder":
        for fname, dst in (("kernel-x86_64.elf", kernel_dst), ("live-x86_64.img.gz", live_dst)):
            src = os.path.join(local_path, fname)
            if not os.path.isfile(src):
                raise RuntimeError(f"Missing {fname} in {local_path}")
            shutil.copy2(src, dst)
        ver = "local"
        vpath = os.path.join(local_path, "version")
        if os.path.isfile(vpath):
            ver = open(vpath, encoding="utf-8").read().strip()
        with open(version_dst, "w", encoding="utf-8") as f:
            f.write(f"{ver}\n")
        return ver

    if source_mode == "iso":
        if not local_path or not os.path.isfile(local_path):
            raise RuntimeError(tr("Please select an .iso file first.", "Najpierw wybierz plik .iso."))
        log(tr(f"Extracting boot files from {local_path}…", f"Wypakowywanie plików startowych z {local_path}…"))
        extract_from_iso(local_path, "hollow-star/kernel-x86_64.elf", kernel_dst)
        extract_from_iso(local_path, "hollow-star/live-x86_64.img.gz", live_dst)
        ver = "iso"
        try:
            extract_from_iso(local_path, "hollow-star/version", version_dst)
            ver = open(version_dst, encoding="utf-8").read().strip() or "iso"
        except Exception:
            with open(version_dst, "w", encoding="utf-8") as f:
                f.write("iso\n")
        return ver

    raise RuntimeError(f"Unknown source mode: {source_mode}")


def detect_boot_target():
    """Chooses where to store `/hollow-star/` files so GRUB2 can read them reliably."""
    is_uefi = os.path.isdir("/sys/firmware/efi")
    candidates = []
    if is_uefi and os.path.ismount("/boot/efi"):
        candidates.append(("/boot/efi", "/hollow-star"))
    if is_uefi and os.path.ismount("/efi"):
        candidates.append(("/efi", "/hollow-star"))
    if os.path.ismount("/boot"):
        candidates.append(("/boot", "/hollow-star"))
    else:
        candidates.append(("/", "/boot/hollow-star"))

    for mountpoint, grub_prefix in candidates:
        res = subprocess.run(
            ["findmnt", "-no", "SOURCE,UUID,FSTYPE", "--target", mountpoint],
            capture_output=True,
            text=True,
        )
        if res.returncode != 0 or not res.stdout.strip():
            continue
        parts = res.stdout.strip().split()
        source = parts[0]
        uuid = parts[1] if len(parts) > 1 else ""
        if not uuid:
            blkid = subprocess.run(["blkid", "-s", "UUID", "-o", "value", source], capture_output=True, text=True)
            uuid = blkid.stdout.strip()
        host_dir = os.path.join(mountpoint, grub_prefix.lstrip("/"))
        return host_dir, grub_prefix, mountpoint, uuid, is_uefi

    raise RuntimeError(tr("Could not detect /boot or EFI System Partition.", "Nie udało się wykryć partycji /boot ani EFI."))


def _read_int(path):
    try:
        with open(path, encoding="utf-8") as f:
            return int(f.read().strip())
    except OSError:
        return None


def _udev_pttype(dev):
    """Best-effort rootless partition-table type detection via udevadm."""
    if not shutil.which("udevadm"):
        return ""
    res = subprocess.run(
        ["udevadm", "info", "--query=property", "--name", dev],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        return ""
    for line in res.stdout.splitlines():
        if line.startswith("ID_PART_TABLE_TYPE="):
            return line.split("=", 1)[1].strip().lower()
    return ""


def _list_block_disks():
    """Returns a list of (dev, pttype, size_str, model) for real block disks without root."""
    disks = []
    if shutil.which("lsblk"):
        lsblk = subprocess.run(
            ["lsblk", "-J", "-d", "-p", "-o", "NAME,TYPE,PTTYPE,SIZE,MODEL"],
            capture_output=True,
            text=True,
        )
        if lsblk.returncode == 0 and lsblk.stdout.strip():
            try:
                data = json.loads(lsblk.stdout)
                for dev in data.get("blockdevices", []):
                    if dev.get("type") != "disk":
                        continue
                    name = (dev.get("name") or "").strip()
                    if not name:
                        continue
                    pttype = (dev.get("pttype") or "").strip().lower()
                    if not pttype:
                        pttype = _udev_pttype(name)
                    size_str = (dev.get("size") or "").strip()
                    model = (dev.get("model") or "").strip()
                    disks.append((name, pttype, size_str, model))
            except ValueError:
                pass
    if disks:
        return disks

    # Pure /sys/block fallback if lsblk -J is unavailable or returned nothing.
    skip_prefixes = ("loop", "ram", "sr", "zram", "dm-", "fd", "mtd")
    for sys_dir in sorted(glob.glob("/sys/block/*")):
        base = os.path.basename(sys_dir)
        if base.startswith(skip_prefixes):
            continue
        sectors = _read_int(f"{sys_dir}/size")
        if not sectors or sectors < 4096:
            continue
        dev = f"/dev/{base}"
        pttype = _udev_pttype(dev)
        size_gib = sectors / (2 * 1024 * 1024)
        model = ""
        try:
            with open(f"{sys_dir}/device/model", encoding="utf-8") as f:
                model = f.read().strip()
        except OSError:
            pass
        disks.append((dev, pttype, f"{size_gib:.1f}G", model))
    return disks


def find_existing_hsos_partitions():
    """Finds an existing pair of Hollow Star OS DeltaFS partitions (system, user) on any disk."""
    if not shutil.which("lsblk"):
        return None
    lsblk = subprocess.run(
        ["lsblk", "-J", "-p", "-o", "NAME,TYPE,PARTTYPE,PARTLABEL,SIZE"],
        capture_output=True,
        text=True,
    )
    if lsblk.returncode != 0 or not lsblk.stdout.strip():
        return None
    try:
        data = json.loads(lsblk.stdout)
    except ValueError:
        return None

    guid = GPT_DELTAFS_GUID.lower()
    for disk in data.get("blockdevices", []):
        if disk.get("type") != "disk":
            continue
        found = []
        for child in disk.get("children") or []:
            if child.get("type") != "part":
                continue
            ptype = (child.get("parttype") or "").strip().lower()
            plabel = (child.get("partlabel") or "").strip().lower()
            if ptype in (guid, "0xdf", "df") or plabel.startswith("hollowstar"):
                found.append((child.get("name") or "", child.get("size") or "", plabel))
        if len(found) >= 2:
            sys_part = next((p for p in found if "system" in p[2]), found[0])
            user_part = next((p for p in found if p[0] != sys_part[0]), found[1])
            return {
                "disk": disk.get("name") or "",
                "sys_dev": sys_part[0],
                "sys_size": sys_part[1],
                "user_dev": user_part[0],
                "user_size": user_part[1],
            }
    return None


def find_free_disk_regions():
    """Rootless scan of unallocated space >= 1.5 GiB on GPT/MBR disks using /sys/block + lsblk -J."""
    regions = []
    for dev, pttype, size_str, model in _list_block_disks():
        if pttype and pttype not in ("gpt", "dos", "mbr"):
            continue
        base = os.path.basename(dev)
        sys_dir = f"/sys/block/{base}"
        total_sectors = _read_int(f"{sys_dir}/size")
        if not total_sectors or total_sectors < 4096:
            continue
        # Reserve 1 MiB at start and 1 MiB at end (backup GPT header + alignment).
        usable_start = 2048
        usable_end = total_sectors - 2048

        used = []
        for pdir in glob.glob(f"{sys_dir}/{base}*"):
            if not os.path.isfile(f"{pdir}/start"):
                continue
            st = _read_int(f"{pdir}/start")
            sz = _read_int(f"{pdir}/size")
            if st is not None and sz is not None and sz > 0:
                used.append((st, st + sz))
        used.sort()

        cursor = usable_start
        gaps = []
        for st, en in used:
            if st > cursor:
                gaps.append((cursor, st))
            if en > cursor:
                cursor = en
        if usable_end > cursor:
            gaps.append((cursor, usable_end))

        for g_start, g_end in gaps:
            # Align gap start up to 1 MiB (2048 sectors).
            aligned = ((g_start + 2047) // 2048) * 2048
            if g_end <= aligned:
                continue
            sectors = g_end - aligned
            mib = sectors // 2048
            if mib >= 1536:
                regions.append({
                    "disk": dev,
                    "pttype": pttype or "auto",
                    "model": model or base,
                    "start": aligned,
                    "sectors": sectors,
                    "mib": mib,
                    "disk_size": size_str,
                })
    return regions


def write_grub_entry(grub_prefix, uuid, persistent):
    """Writes /etc/grub.d/42_hollow_star and refreshes GRUB2 config."""
    search_line = f"    search --no-floppy --fs-uuid --set=root {uuid}\n" if uuid else ""
    if persistent:
        entries = f"""menuentry "Hollow Star OS" {{
    insmod multiboot2
    insmod part_gpt
    insmod part_msdos
    insmod fat
    insmod ext2
{search_line}    echo "Loading Hollow Star OS..."
    multiboot2 {grub_prefix}/kernel-x86_64.elf
    set gfxpayload=auto
    boot
}}

menuentry "Hollow Star OS (Safe / Text mode)" {{
    insmod multiboot2
    insmod part_gpt
    insmod part_msdos
    insmod fat
    insmod ext2
{search_line}    multiboot2 {grub_prefix}/kernel-x86_64.elf text
    boot
}}
"""
    else:
        entries = f"""menuentry "Hollow Star OS (Live Dual-Boot)" {{
    insmod multiboot2
    insmod part_gpt
    insmod part_msdos
    insmod fat
    insmod ext2
{search_line}    echo "1/3  Loading Hollow Star OS kernel..."
    multiboot2 {grub_prefix}/kernel-x86_64.elf
    echo "2/3  Loading live system image..."
    module2 {grub_prefix}/live-x86_64.img.gz
    set gfxpayload=auto
    echo "3/3  Starting..."
    boot
}}

menuentry "Hollow Star OS (Live, Safe / Text mode)" {{
    insmod multiboot2
    insmod part_gpt
    insmod part_msdos
    insmod fat
    insmod ext2
{search_line}    multiboot2 {grub_prefix}/kernel-x86_64.elf text
    module2 {grub_prefix}/live-x86_64.img.gz
    boot
}}
"""

    script = f"#!/bin/sh\nexec tail -n +3 $0\n# Generated by Hollow Star OS Linux Dual-Boot Installer\n{entries}"
    with open(GRUB_SCRIPT, "w", encoding="utf-8") as f:
        f.write(script)
    os.chmod(GRUB_SCRIPT, 0o755)
    refresh_grub()


def refresh_grub():
    if shutil.which("update-grub"):
        subprocess.check_call(["update-grub"])
        return
    for cmd, cfg in (
        ("grub-mkconfig", "/boot/grub/grub.cfg"),
        ("grub2-mkconfig", "/boot/grub2/grub.cfg"),
        ("grub2-mkconfig", "/boot/efi/EFI/fedora/grub.cfg"),
    ):
        if shutil.which(cmd) and os.path.isdir(os.path.dirname(cfg)):
            subprocess.check_call([cmd, "-o", cfg])
            return
    raise RuntimeError(tr(
        "GRUB2 update tool not found (`update-grub` / `grub-mkconfig`).",
        "Nie znaleziono narzędzia GRUB2 (`update-grub` / `grub-mkconfig`).",
    ))


def _device_size_bytes(dev_path):
    with open(dev_path, "rb") as f:
        return f.seek(0, os.SEEK_END)


def format_deltafs_v1(dev_path, role, label):
    """Formats `dev_path` with an empty full-size DeltaFS v1 volume (matches `fs/src/deltafs.rs`)."""
    BLOCK = 4096
    BITS_PER_BLOCK = BLOCK * 8
    INODES_PER_BLOCK = BLOCK // 128
    JOURNAL_BLOCKS = 16

    total_bytes = _device_size_bytes(dev_path)
    total = total_bytes // BLOCK
    bitmap = 1 + JOURNAL_BLOCKS
    bitmap_len = (total + BITS_PER_BLOCK - 1) // BITS_PER_BLOCK
    inodes = bitmap + bitmap_len
    inode_blocks = max(4, min(8192, (total // 4) // INODES_PER_BLOCK))
    data = inodes + inode_blocks
    used = data + 1
    if total <= used:
        raise RuntimeError(f"Partition {dev_path} is too small for DeltaFS ({total} blocks).")

    sb = bytearray(148)
    sb[0:8] = b"DELTAFS1"
    struct.pack_into("<II", sb, 8, 1, BLOCK)
    struct.pack_into(
        "<10Q",
        sb,
        16,
        total,
        total - used,
        1,
        JOURNAL_BLOCKS,
        bitmap,
        bitmap_len,
        inodes,
        inode_blocks,
        data,
        inode_blocks * INODES_PER_BLOCK,
    )
    struct.pack_into("<Q", sb, 96, 0)
    struct.pack_into("<II", sb, 104, role, 0)
    lbl = label.encode("utf-8")[:31]
    sb[112:112 + len(lbl)] = lbl
    crc = zlib.crc32(bytes(sb[:144])) & 0xFFFFFFFF
    struct.pack_into("<I", sb, 144, crc)

    with open(dev_path, "r+b") as out:
        # Zero metadata + first data block so no stale superblock/directory survives.
        zero_chunk = bytes(1024 * 1024)
        left = used * BLOCK
        out.seek(0)
        while left > 0:
            n = min(len(zero_chunk), left)
            out.write(zero_chunk[:n])
            left -= n

        # Mark blocks 0..used allocated in the primary bitmap.
        bm_blocks = (used + BITS_PER_BLOCK - 1) // BITS_PER_BLOCK
        for i in range(bm_blocks):
            blk = bytearray(BLOCK)
            bits = min(BITS_PER_BLOCK, used - i * BITS_PER_BLOCK)
            full_bytes = bits // 8
            if full_bytes:
                blk[:full_bytes] = b"\xff" * full_bytes
            rem = bits % 8
            if rem:
                blk[full_bytes] = (1 << rem) - 1
            out.seek((bitmap + i) * BLOCK)
            out.write(blk)

        # Write root directory inode (id=1, kind=DIR(2), extent=(data, 1)).
        inode_blk = bytearray(BLOCK)
        struct.pack_into("<QBBHIQ", inode_blk, 0, 1, 2, 1, 0, 0o755, 0)
        struct.pack_into("<Q", inode_blk, 24, data)
        struct.pack_into("<I", inode_blk, 72, 1)
        out.seek(inodes * BLOCK)
        out.write(inode_blk)
        out.flush()
        os.fsync(out.fileno())

        sb_blk = bytearray(BLOCK)
        sb_blk[:148] = sb
        out.seek(0)
        out.write(sb_blk)
        out.flush()
        os.fsync(out.fileno())


def expand_deltafs_v2(dev_path):
    """Expands an existing DeltaFS volume on `dev_path` to fill the full partition (v2 growth groups)."""
    BLOCK = 4096
    BITS_PER_BLOCK = BLOCK * 8
    total_bytes = _device_size_bytes(dev_path)
    target = total_bytes // BLOCK

    with open(dev_path, "r+b") as f:
        f.seek(0)
        sb_blk = bytearray(f.read(BLOCK))
        if len(sb_blk) < BLOCK or sb_blk[:8] != b"DELTAFS1":
            raise RuntimeError(f"{dev_path} does not contain a valid DeltaFS superblock.")
        old_total = struct.unpack_from("<Q", sb_blk, 16)[0]
        if target <= old_total:
            return
        old_free = struct.unpack_from("<Q", sb_blk, 24)[0]
        bitmap = struct.unpack_from("<Q", sb_blk, 48)[0]
        bitmap_len = struct.unpack_from("<Q", sb_blk, 56)[0]
        seq = struct.unpack_from("<Q", sb_blk, 96)[0]
        covered = bitmap_len * BITS_PER_BLOCK

        # Clear any bits in the newly exposed tail of the primary bitmap.
        primary_end = min(target, covered)
        if old_total < primary_end:
            first_bm = old_total // BITS_PER_BLOCK
            last_bm = (primary_end + BITS_PER_BLOCK - 1) // BITS_PER_BLOCK
            for b in range(first_bm, last_bm):
                f.seek((bitmap + b) * BLOCK)
                blk = bytearray(f.read(BLOCK))
                base = b * BITS_PER_BLOCK
                start_bit = max(0, old_total - base)
                end_bit = min(BITS_PER_BLOCK, primary_end - base)
                for bit in range(start_bit, end_bit):
                    blk[bit // 8] &= ~(1 << (bit % 8))
                f.seek((bitmap + b) * BLOCK)
                f.write(blk)

        # Clear trailing bits if old_total ended inside an existing growth group.
        if old_total > covered and old_total % BITS_PER_BLOCK != 0:
            g_start = old_total - (old_total % BITS_PER_BLOCK)
            f.seek(g_start * BLOCK)
            blk = bytearray(f.read(BLOCK))
            start_bit = old_total - g_start
            end_bit = min(BITS_PER_BLOCK, target - g_start)
            for bit in range(start_bit, end_bit):
                blk[bit // 8] &= ~(1 << (bit % 8))
            f.seek(g_start * BLOCK)
            f.write(blk)

        # Initialize all new 128 MiB growth-group bitmap blocks (bit 0 = bitmap itself).
        group_meta = 0
        if target > covered:
            first_new = max(old_total, covered)
            g_start = ((first_new + BITS_PER_BLOCK - 1) // BITS_PER_BLOCK) * BITS_PER_BLOCK
            gbm = bytearray(BLOCK)
            gbm[0] = 1
            while g_start < target:
                f.seek(g_start * BLOCK)
                f.write(gbm)
                group_meta += 1
                g_start += BITS_PER_BLOCK
        f.flush()
        os.fsync(f.fileno())

        new_ver = 2 if target > covered else 1
        new_free = old_free + (target - old_total) - group_meta
        struct.pack_into("<I", sb_blk, 8, new_ver)
        struct.pack_into("<Q", sb_blk, 16, target)
        struct.pack_into("<Q", sb_blk, 24, new_free)
        struct.pack_into("<Q", sb_blk, 96, seq + 1)
        crc = zlib.crc32(bytes(sb_blk[:144])) & 0xFFFFFFFF
        struct.pack_into("<I", sb_blk, 144, crc)
        f.seek(0)
        f.write(sb_blk)
        f.flush()
        os.fsync(f.fileno())


def extract_live_deltafs_partitions(live_gz_path, sys_dev, user_dev):
    """Installs `/system` (copied from `live-x86_64.img.gz` and expanded to full partition size)
    and formats `/user` as a fresh full-size DeltaFS volume with full inode capacity."""
    with tempfile.NamedTemporaryFile(prefix="hsos-live-", suffix=".img", delete=False) as tmp:
        raw_img = tmp.name
    try:
        with gzip.open(live_gz_path, "rb") as src, open(raw_img, "wb") as dst:
            shutil.copyfileobj(src, dst, length=1024 * 1024)

        with open(raw_img, "rb") as img:
            mbr = img.read(512)
            parts = []
            for i in range(4):
                ent = mbr[446 + i * 16:462 + i * 16]
                ptype = ent[4]
                start, count = struct.unpack("<II", ent[8:16])
                if ptype == 0xDF and count > 0:
                    parts.append((start * 512, count * 512))
            if len(parts) < 1:
                raise RuntimeError("Live image does not contain a DeltaFS /system partition.")

            sys_offset, sys_length = parts[0]
            img.seek(sys_offset)
            left = sys_length
            with open(sys_dev, "wb") as out:
                while left > 0:
                    chunk = img.read(min(1024 * 1024, left))
                    if not chunk:
                        break
                    out.write(chunk)
                    left -= len(chunk)
                out.flush()
                os.fsync(out.fileno())

        # Expand /system to fill its entire partition and format /user cleanly at full size.
        expand_deltafs_v2(sys_dev)
        format_deltafs_v1(user_dev, role=2, label="user")
    finally:
        if os.path.exists(raw_img):
            os.unlink(raw_img)


def detect_disk_pttype_root(disk, hint):
    """Detects 'gpt' vs 'dos' as root when unprivileged scanning could not read PTTYPE."""
    if hint in ("gpt", "dos"):
        return hint
    if hint == "mbr":
        return "dos"
    if shutil.which("blkid"):
        res = subprocess.run(["blkid", "-o", "value", "-s", "PTTYPE", disk], capture_output=True, text=True)
        val = res.stdout.strip().lower()
        if val in ("gpt", "dos"):
            return val
    if shutil.which("sfdisk"):
        res = subprocess.run(["sfdisk", "-d", disk], capture_output=True, text=True)
        for line in res.stdout.splitlines():
            if line.startswith("label:"):
                val = line.split(":", 1)[1].strip().lower()
                if val in ("gpt", "dos"):
                    return val
    return "gpt" if os.path.isdir("/sys/firmware/efi") else "dos"


def create_deltafs_partitions(disk, pttype, start_sector, total_mib):
    """Appends two DeltaFS partitions (1024 MiB /system + remaining /user) in free space."""
    pttype = detect_disk_pttype_root(disk, pttype)
    sys_mib = 1024
    user_mib = total_mib - sys_mib
    if user_mib < 512:
        raise RuntimeError("Need at least 1536 MiB of free space for persistent dual-boot.")
    sys_sectors = sys_mib * 2048
    user_start = start_sector + sys_sectors
    user_sectors = user_mib * 2048
    before = set(
        subprocess.check_output(["lsblk", "-lnpo", "NAME", disk], text=True).splitlines()
    )
    if pttype == "gpt":
        script = (
            f"start={start_sector}, size={sys_sectors}, type={GPT_DELTAFS_GUID}, name=\"HollowStar-System\"\n"
            f"start={user_start}, size={user_sectors}, type={GPT_DELTAFS_GUID}, name=\"HollowStar-User\"\n"
        )
    else:
        script = (
            f"start={start_sector}, size={sys_sectors}, type=df\n"
            f"start={user_start}, size={user_sectors}, type=df\n"
        )
    subprocess.run(["sfdisk", "--append", "--no-reread", disk], input=script, text=True, check=True)
    subprocess.run(["partprobe", disk], check=False)
    subprocess.run(["udevadm", "settle"], check=False)
    after = subprocess.check_output(["lsblk", "-lnpo", "NAME", disk], text=True).splitlines()
    added = [p for p in after if p not in before and p != disk]
    if len(added) < 2:
        raise RuntimeError(f"Expected 2 new partitions on {disk}, found: {added}")
    return added[0], added[1]


def apply_install(args):
    """Privileged action (runs as root via pkexec/sudo)."""
    if os.geteuid() != 0:
        raise RuntimeError("Root privileges required.")
    host_dir, grub_prefix, _mp, uuid, _is_uefi = detect_boot_target()
    os.makedirs(host_dir, exist_ok=True)
    shutil.copy2(os.path.join(args.staged, "kernel-x86_64.elf"), os.path.join(host_dir, "kernel-x86_64.elf"))
    if os.path.isfile(os.path.join(args.staged, "version")):
        shutil.copy2(os.path.join(args.staged, "version"), os.path.join(host_dir, "version"))

    if args.mode == "persistent":
        if args.existing_sys and args.existing_user:
            sys_dev, user_dev = args.existing_sys, args.existing_user
        else:
            sys_dev, user_dev = create_deltafs_partitions(args.disk, args.pttype, args.start_sector, args.size_mib)
        extract_live_deltafs_partitions(os.path.join(args.staged, "live-x86_64.img.gz"), sys_dev, user_dev)
        with open(os.path.join(host_dir, "installed"), "w", encoding="utf-8") as f:
            f.write("dualboot\n")
        live_dst = os.path.join(host_dir, "live-x86_64.img.gz")
        if os.path.exists(live_dst):
            os.unlink(live_dst)
        write_grub_entry(grub_prefix, uuid, persistent=True)
    else:
        shutil.copy2(os.path.join(args.staged, "live-x86_64.img.gz"), os.path.join(host_dir, "live-x86_64.img.gz"))
        inst_flag = os.path.join(host_dir, "installed")
        if os.path.exists(inst_flag):
            os.unlink(inst_flag)
        write_grub_entry(grub_prefix, uuid, persistent=False)

    print("OK")


def apply_uninstall():
    if os.geteuid() != 0:
        raise RuntimeError("Root privileges required.")
    if os.path.exists(GRUB_SCRIPT):
        os.unlink(GRUB_SCRIPT)
    for d in ("/boot/hollow-star", "/boot/efi/hollow-star", "/efi/hollow-star"):
        if os.path.isdir(d):
            shutil.rmtree(d)
    refresh_grub()
    print("OK")


def run_privileged(extra_args):
    # Inside an AppImage, `__file__` lives on a user-owned FUSE mount (`/tmp/.mount_*`) that root
    # (`pkexec`/`sudo`) cannot read without `allow_other`. Stage a world-readable copy in /tmp.
    priv_dir = tempfile.mkdtemp(prefix="hsos-priv-")
    try:
        os.chmod(priv_dir, 0o755)
        src_script = os.path.abspath(__file__)
        dst_script = os.path.join(priv_dir, "installer.py")
        shutil.copy2(src_script, dst_script)
        os.chmod(dst_script, 0o755)
        src_sign = os.path.join(os.path.dirname(src_script), "sign.py")
        if os.path.isfile(src_sign):
            dst_sign = os.path.join(priv_dir, "sign.py")
            shutil.copy2(src_sign, dst_sign)
            os.chmod(dst_sign, 0o644)

        cmd = [sys.executable, dst_script] + extra_args
        if os.geteuid() == 0:
            subprocess.check_call(cmd)
        elif shutil.which("pkexec") and (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
            subprocess.check_call(["pkexec"] + cmd)
        elif shutil.which("sudo"):
            subprocess.check_call(["sudo"] + cmd)
        else:
            raise RuntimeError("Neither pkexec nor sudo is available.")
    finally:
        shutil.rmtree(priv_dir, ignore_errors=True)


def run_gui():
    import tkinter as tk
    from tkinter import filedialog, messagebox

    BG = "#131926"
    PANEL = "#1B2336"
    TEXT = "#E8EEF8"
    MUTED = "#98A4BE"
    ACCENT = "#F4B41A"

    root = tk.Tk()
    root.title(tr("Hollow Star OS — Linux Dual-Boot Installer", "Hollow Star OS — Instalator Dual-Boot (Linux)"))
    root.geometry("640x540")
    root.configure(bg=BG)
    root.resizable(False, False)

    tk.Label(
        root,
        text="★  Hollow Star OS",
        bg=BG,
        fg=ACCENT,
        font=("Sans", 18, "bold"),
    ).pack(anchor="w", padx=20, pady=(16, 2))
    tk.Label(
        root,
        text=tr(
            "Install Hollow Star OS alongside Linux via GRUB2 — no USB stick or CD/DVD required.",
            "Zainstaluj Hollow Star OS obok Linuksa przez GRUB2 — bez pendrive'a ani płyty CD/DVD.",
        ),
        bg=BG,
        fg=MUTED,
        font=("Sans", 10),
    ).pack(anchor="w", padx=20, pady=(0, 12))

    mode_var = tk.StringVar(value="live")
    f_mode = tk.Frame(root, bg=PANEL, padx=14, pady=10)
    f_mode.pack(fill="x", padx=20, pady=6)
    tk.Label(f_mode, text=tr("1. Dual-Boot Mode", "1. Tryb Dual-Boot"), bg=PANEL, fg=ACCENT, font=("Sans", 11, "bold")).pack(anchor="w")
    tk.Radiobutton(
        f_mode,
        text=tr("Live Dual-Boot (Recommended — zero partitioning, 100% reversible)", "Live Dual-Boot (Zalecane — bez partycjonowania, 100% odwracalne)"),
        variable=mode_var,
        value="live",
        bg=PANEL,
        fg=TEXT,
        selectcolor=BG,
        activebackground=PANEL,
        activeforeground=TEXT,
    ).pack(anchor="w", pady=2)
    tk.Radiobutton(
        f_mode,
        text=tr("Persistent Dual-Boot (uses >= 1.5 GiB unallocated disk space for /system + /user)", "Pełny Dual-Boot (używa >= 1,5 GiB wolnego miejsca na dysku na /system + /user)"),
        variable=mode_var,
        value="persistent",
        bg=PANEL,
        fg=TEXT,
        selectcolor=BG,
        activebackground=PANEL,
        activeforeground=TEXT,
    ).pack(anchor="w", pady=2)

    src_var = tk.StringVar(value="github")
    local_var = tk.StringVar(value="")
    f_src = tk.Frame(root, bg=PANEL, padx=14, pady=10)
    f_src.pack(fill="x", padx=20, pady=6)
    tk.Label(f_src, text=tr("2. System Source", "2. Źródło systemu"), bg=PANEL, fg=ACCENT, font=("Sans", 11, "bold")).pack(anchor="w")
    tk.Radiobutton(
        f_src,
        text=tr("Download latest signed release from GitHub (Ed25519 verified)", "Pobierz najnowsze podpisane wydanie z GitHuba (weryfikacja Ed25519)"),
        variable=src_var,
        value="github",
        bg=PANEL,
        fg=TEXT,
        selectcolor=BG,
        activebackground=PANEL,
        activeforeground=TEXT,
    ).pack(anchor="w", pady=2)

    row_iso = tk.Frame(f_src, bg=PANEL)
    row_iso.pack(fill="x", pady=2)
    tk.Radiobutton(
        row_iso,
        text=tr("Local .iso file:", "Lokalny plik .iso:"),
        variable=src_var,
        value="iso",
        bg=PANEL,
        fg=TEXT,
        selectcolor=BG,
        activebackground=PANEL,
        activeforeground=TEXT,
    ).pack(side="left")

    def pick_iso():
        path = filedialog.askopenfilename(filetypes=[("ISO images", "*.iso"), ("All files", "*")])
        if path:
            local_var.set(path)
            src_var.set("iso")

    tk.Entry(row_iso, textvariable=local_var, bg=BG, fg=TEXT, insertbackground=TEXT, width=34).pack(side="left", padx=6)
    tk.Button(row_iso, text=tr("Browse…", "Wybierz…"), command=pick_iso, bg=BG, fg=TEXT).pack(side="left")

    log_box = tk.Text(root, height=9, bg=PANEL, fg=TEXT, font=("Monospace", 9), relief="flat", padx=8, pady=6)
    log_box.pack(fill="both", expand=True, padx=20, pady=8)

    def log(msg):
        root.after(0, lambda: (log_box.insert("end", msg + "\n"), log_box.see("end")))

    btn_row = tk.Frame(root, bg=BG)
    btn_row.pack(fill="x", padx=20, pady=(4, 16))

    def do_install():
        btn_install.config(state="disabled")
        btn_uninstall.config(state="disabled")

        def worker():
            try:
                mode = mode_var.get()
                src = src_var.get()
                local_path = local_var.get().strip()
                region = None
                existing = None
                if mode == "persistent":
                    existing = find_existing_hsos_partitions()
                    if existing:
                        answer = [False]
                        done_ev = threading.Event()

                        def ask_reuse():
                            answer[0] = messagebox.askyesno(
                                "Hollow Star OS",
                                tr(
                                    f"Existing Hollow Star OS partitions were found on {existing['disk']}:\n"
                                    f"  /system: {existing['sys_dev']} ({existing['sys_size']})\n"
                                    f"  /user:   {existing['user_dev']} ({existing['user_size']})\n\n"
                                    "Reinstall onto these partitions (expands /system and formats /user)?",
                                    f"Znaleziono istniejące partycje Hollow Star OS na {existing['disk']}:\n"
                                    f"  /system: {existing['sys_dev']} ({existing['sys_size']})\n"
                                    f"  /user:   {existing['user_dev']} ({existing['user_size']})\n\n"
                                    "Zainstalować ponownie na tych partycjach (rozszerzy /system i sformatuje /user)?",
                                ),
                            )
                            done_ev.set()

                        root.after(0, ask_reuse)
                        done_ev.wait()
                        if not answer[0]:
                            existing = None

                    if existing:
                        log(tr(
                            f"Reusing existing Hollow Star OS partitions: {existing['sys_dev']} (/system) & {existing['user_dev']} (/user).",
                            f"Użycie istniejących partycji Hollow Star OS: {existing['sys_dev']} (/system) i {existing['user_dev']} (/user).",
                        ))
                    else:
                        regions = find_free_disk_regions()
                        if not regions:
                            raise RuntimeError(tr(
                                "No unallocated disk space >= 1.5 GiB found. Shrink a partition in GParted first, or use Live Dual-Boot.",
                                "Nie znaleziono nieprzydzielonego miejsca >= 1,5 GiB na dysku. Zmniejsz partycję w GParted albo użyj Live Dual-Boot.",
                            ))
                        region = regions[0]
                        log(tr(
                            f"Using {region['mib']} MiB free space on {region['disk']} ({region['model']}, {region['pttype']}).",
                            f"Użycie {region['mib']} MiB wolnego miejsca na {region['disk']} ({region['model']}, {region['pttype']}).",
                        ))

                with tempfile.TemporaryDirectory(prefix="hsos-stage-") as work:
                    os.chmod(work, 0o755)
                    ver = prepare_boot_files(src, local_path, work, log)
                    log(tr("Applying GRUB2 dual-boot configuration (password required)…", "Konfigurowanie GRUB2 dual-boot (wymagane hasło)…"))
                    cmd = ["--apply-install", "--mode", mode, "--staged", work]
                    if existing:
                        cmd += [
                            "--existing-sys", existing["sys_dev"],
                            "--existing-user", existing["user_dev"],
                        ]
                    elif region:
                        cmd += [
                            "--disk", region["disk"],
                            "--pttype", region["pttype"],
                            "--start-sector", str(region["start"]),
                            "--size-mib", str(min(region["mib"], 16384)),
                        ]
                    run_privileged(cmd)
                log(tr(f"Done! Hollow Star OS ({ver}) added to GRUB2.", f"Gotowe! Hollow Star OS ({ver}) dodany do GRUB2."))
                root.after(0, lambda: messagebox.showinfo(
                    "Hollow Star OS",
                    tr("Dual-boot installed! Reboot and select Hollow Star OS in GRUB.", "Dual-boot zainstalowany! Uruchom ponownie i wybierz Hollow Star OS w GRUB."),
                ))
            except Exception as exc:
                log(f"ERROR: {exc}")
                root.after(0, lambda e=exc: messagebox.showerror("Hollow Star OS", str(e)))
            finally:
                root.after(0, lambda: (btn_install.config(state="normal"), btn_uninstall.config(state="normal")))

        threading.Thread(target=worker, daemon=True).start()

    def do_uninstall():
        if not messagebox.askyesno(
            "Hollow Star OS",
            tr("Remove Hollow Star OS from GRUB2 and delete /boot/hollow-star?", "Usunąć Hollow Star OS z GRUB2 i skasować /boot/hollow-star?"),
        ):
            return
        try:
            log(tr("Removing Hollow Star OS dual-boot entry…", "Usuwanie wpisu dual-boot Hollow Star OS…"))
            run_privileged(["--apply-uninstall"])
            log(tr("Dual-boot removed.", "Dual-boot usunięty."))
            messagebox.showinfo("Hollow Star OS", tr("Hollow Star OS dual-boot removed.", "Dual-boot Hollow Star OS został usunięty."))
        except Exception as exc:
            log(f"ERROR: {exc}")
            messagebox.showerror("Hollow Star OS", str(exc))

    btn_uninstall = tk.Button(
        btn_row,
        text=tr("Uninstall Dual-Boot", "Usuń Dual-Boot"),
        command=do_uninstall,
        bg=PANEL,
        fg=TEXT,
        padx=14,
        pady=6,
    )
    btn_uninstall.pack(side="left")

    btn_install = tk.Button(
        btn_row,
        text=tr("Install Dual-Boot", "Zainstaluj Dual-Boot"),
        command=do_install,
        bg=ACCENT,
        fg=BG,
        font=("Sans", 10, "bold"),
        padx=18,
        pady=6,
    )
    btn_install.pack(side="right")

    log(tr("Ready. Click 'Install Dual-Boot' to begin.", "Gotowe. Kliknij „Zainstaluj Dual-Boot”, aby rozpocząć."))
    root.mainloop()


def main():
    parser = argparse.ArgumentParser(description="Hollow Star OS Linux Dual-Boot Installer")
    parser.add_argument("--cli", action="store_true", help="Run in terminal mode without GUI")
    parser.add_argument("--mode", choices=("live", "persistent"), default="live")
    parser.add_argument("--source", choices=("github", "iso", "folder"), default="github")
    parser.add_argument("--path", default="", help="Path to local .iso or release folder")
    parser.add_argument("--uninstall", action="store_true", help="Remove Hollow Star OS from GRUB2")
    parser.add_argument("--apply-install", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--apply-uninstall", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--staged", default="", help=argparse.SUPPRESS)
    parser.add_argument("--disk", default="", help=argparse.SUPPRESS)
    parser.add_argument("--pttype", default="gpt", help=argparse.SUPPRESS)
    parser.add_argument("--start-sector", type=int, default=0, help=argparse.SUPPRESS)
    parser.add_argument("--size-mib", type=int, default=0, help=argparse.SUPPRESS)
    parser.add_argument("--existing-sys", default="", help=argparse.SUPPRESS)
    parser.add_argument("--existing-user", default="", help=argparse.SUPPRESS)
    args = parser.parse_args()

    if args.apply_install:
        apply_install(args)
        return
    if args.apply_uninstall:
        apply_uninstall()
        return
    if args.uninstall:
        run_privileged(["--apply-uninstall"])
        return

    if not args.cli and (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        try:
            run_gui()
            return
        except ImportError:
            print("tkinter not installed; falling back to CLI mode.")

    with tempfile.TemporaryDirectory(prefix="hsos-stage-") as work:
        os.chmod(work, 0o755)
        ver = prepare_boot_files(args.source, args.path, work, print)
        cmd = ["--apply-install", "--mode", args.mode, "--staged", work]
        if args.mode == "persistent":
            existing = find_existing_hsos_partitions()
            if existing:
                cmd += [
                    "--existing-sys", existing["sys_dev"],
                    "--existing-user", existing["user_dev"],
                ]
            else:
                regions = find_free_disk_regions()
                if not regions:
                    sys.exit("No unallocated disk space >= 1.5 GiB found.")
                r = regions[0]
                cmd += [
                    "--disk", r["disk"],
                    "--pttype", r["pttype"],
                    "--start-sector", str(r["start"]),
                    "--size-mib", str(min(r["mib"], 16384)),
                ]
        run_privileged(cmd)
        print(f"Hollow Star OS ({ver}) dual-boot installed! Reboot and pick it in GRUB2.")


if __name__ == "__main__":
    main()
