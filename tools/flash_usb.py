#!/usr/bin/env python3
"""Writes Hollow Star OS to a USB stick (macOS and Linux). Asks before it erases anything.

  python3 tools/flash_usb.py                     choose a disk from the list
  python3 tools/flash_usb.py --list              only show the disks
  python3 tools/flash_usb.py --disk /dev/disk4   write to this disk
  python3 tools/flash_usb.py --build             build a new image first
"""

import argparse
import json
import platform
import plistlib
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
IMAGE = REPO / "target" / "hollow-star-os-usb.img"
# Larger disks are more likely backups than USB sticks.
LARGE_DISK = 130_000_000_000
SYSTEM_MOUNTS = {"/", "/boot", "/boot/efi", "/home", "/usr", "/var", "[SWAP]"}


@dataclass
class Disk:
    path: str
    size: int
    model: str
    bus: str
    blocked: str  # Why the disk must not be erased, or an empty string.
    mounts: list

    @property
    def name(self):
        return self.path.removeprefix("/dev/")

    def __str__(self):
        mounts = f", zamontowany: {', '.join(self.mounts)}" if self.mounts else ""
        return f"{self.path}  {self.size / 1e9:.1f} GB  {self.model} ({self.bus}){mounts}"


def output(*command):
    return subprocess.check_output(command)


def disks_macos():
    def info(disk):
        return plistlib.loads(output("diskutil", "info", "-plist", disk))

    root = info("/")
    system = {root.get("ParentWholeDisk")}
    for store in root.get("APFSPhysicalStores", []):
        system.add(re.match(r"disk\d+", store["APFSPhysicalStore"])[0])

    everything = plistlib.loads(output("diskutil", "list", "-plist"))
    for entry in everything["AllDisksAndPartitions"]:
        disk = entry["DeviceIdentifier"]
        details = info(disk)
        parts = [entry, *entry.get("Partitions", []), *entry.get("APFSVolumes", [])]
        if disk in system:
            blocked = "systemowy"
        elif details.get("VirtualOrPhysical") == "Virtual":
            blocked = "wirtualny"
        elif not details.get("RemovableMediaOrExternalDevice"):
            blocked = "wewnętrzny"
        else:
            blocked = ""
        yield Disk(
            path=f"/dev/{disk}",
            size=details.get("TotalSize", 0),
            model=details.get("MediaName") or "dysk",
            bus=details.get("BusProtocol") or "?",
            blocked=blocked,
            mounts=[part["MountPoint"] for part in parts if part.get("MountPoint")],
        )


def disks_linux():
    def mounts(device):
        found = [mount for mount in device.get("mountpoints") or [] if mount]
        for child in device.get("children", []):
            found += mounts(child)
        return found

    columns = "PATH,SIZE,TYPE,RM,TRAN,MODEL,MOUNTPOINTS"
    for device in json.loads(output("lsblk", "--json", "-b", "-o", columns))["blockdevices"]:
        if device["type"] != "disk" or device["path"].startswith(("/dev/zram", "/dev/ram")):
            continue
        used = mounts(device)
        if SYSTEM_MOUNTS.intersection(used):
            blocked = "systemowy"
        elif not device["rm"] and device["tran"] != "usb":
            blocked = "wewnętrzny"
        else:
            blocked = ""
        yield Disk(
            path=device["path"],
            size=int(device["size"] or 0),
            model=(device["model"] or "dysk").strip(),
            bus=device["tran"] or "?",
            blocked=blocked,
            mounts=used,
        )


def ask(question):
    try:
        return input(question).strip()
    except EOFError:
        return ""


def yes(question):
    return ask(f"{question} [tak/N]: ").lower() in ("tak", "t", "yes", "y")


def build():
    print("Buduję obraz. To może potrwać kilka minut...")
    subprocess.run([str(REPO / "delta.sh"), "usb"], cwd=REPO, check=True)


def choose(disks, wanted):
    """Returns the disk to erase, or None."""
    allowed = [disk for disk in disks if not disk.blocked]
    if wanted:
        disk = next((d for d in disks if wanted in (d.path, d.name)), None)
        if disk is None:
            print(f"Nie ma dysku {wanted}.")
        elif disk.blocked:
            print(f"Nie zapiszę na {disk.path}, bo to dysk {disk.blocked}.")
        return disk if disk in allowed else None
    if not allowed:
        print("Nie widzę żadnego pendrive'a. Podłącz go i uruchom skrypt jeszcze raz.")
        return None
    while answer := ask(f"Numer dysku (1-{len(allowed)}, Enter = przerwij): "):
        if answer.isdecimal() and 1 <= int(answer) <= len(allowed):
            return allowed[int(answer) - 1]
        print("Nie ma takiego numeru.")
    return None


def confirm(disk):
    print(f"\nWszystkie dane z tego dysku zostaną usunięte:\n  {disk}")
    if disk.size > LARGE_DISK:
        print("To duży dysk, więc sprawdź, czy to na pewno pendrive.")
        return ask(f"Wpisz {disk.name}, żeby go wymazać: ") == disk.name
    return yes("Zapisać na nim Hollow Star OS?")


def write(disk, image, macos):
    print("Zapisuję. Komputer może zapytać o hasło administratora...")
    if macos:
        subprocess.run(["diskutil", "unmountDisk", disk.path], check=True)
        target = disk.path.replace("/dev/", "/dev/r")  # Much faster than the buffered device.
        subprocess.run(["sudo", "dd", f"if={image}", f"of={target}", "bs=4m"], check=True)
        eject = ["diskutil", "eject", disk.path]
    else:
        for mount in disk.mounts:
            subprocess.run(["sudo", "umount", mount], check=True)
        subprocess.run(
            ["sudo", "dd", f"if={image}", f"of={disk.path}", "bs=4M", "conv=fsync"], check=True
        )
        eject = ["sudo", "eject", disk.path]
    subprocess.run(["sync"], check=True)
    ejected = subprocess.run(eject, check=False).returncode == 0
    print("\nGotowe! " + ("Możesz wyjąć pendrive." if ejected else "Wysuń pendrive w systemie."))
    print("Włącz z nim komputer i wybierz pendrive w menu startowym (często F12, F9, F8 lub Esc).")


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--list", action="store_true", help="only show the disks")
    parser.add_argument("--disk", help="disk to erase, for example /dev/disk4 or /dev/sdb")
    parser.add_argument("--image", type=Path, help="image to write instead of the built one")
    parser.add_argument("--build", action="store_true", help="build a new image first")
    args = parser.parse_args()

    macos = platform.system() == "Darwin"
    if not macos and platform.system() != "Linux":
        sys.exit("Ten skrypt działa na macOS i Linuksie.")

    if not args.list:
        image = args.image or IMAGE
        if args.build or (not args.image and not image.exists()):
            build()
        if not image.exists():
            sys.exit(f"Nie ma pliku {image}.")
        print(f"Obraz: {image} ({image.stat().st_size / 2**20:.0f} MiB)")

    disks = list(disks_macos() if macos else disks_linux())
    print("\nDyski:")
    number = 0
    for disk in disks:
        number += not disk.blocked
        label = f" -   {disk}  [{disk.blocked}, zablokowany]" if disk.blocked else f"[{number}]  {disk}"
        print(f"  {label}")
    if args.list:
        return
    disk = choose(disks, args.disk)
    if disk is None:
        sys.exit(1)
    if disk.size < image.stat().st_size:
        sys.exit("Ten dysk jest za mały.")
    if not confirm(disk):
        sys.exit("Przerwano. Nic nie zostało zapisane.")
    write(disk, image, macos)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f"Nie udało się: {' '.join(map(str, error.cmd))}")
    except KeyboardInterrupt:
        sys.exit("\nPrzerwano.")
