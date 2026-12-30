# Dual-Booting Hollow Star OS Alongside Linux (No USB or CD/DVD)

Users who already run Linux with **GRUB2** (Ubuntu, Debian, Linux Mint, Fedora, Arch, etc.) can
install Hollow Star OS directly from Linux using the **Linux Dual-Boot Installer AppImage** —
without needing a USB stick or CD/DVD.

## Modes

1. **Live Dual-Boot (Recommended, zero repartitioning):**
   - Copies the verified `kernel-x86_64.elf` and `live-x86_64.img.gz` into `/boot/efi/hollow-star/`
     (on UEFI) or `/boot/hollow-star/` (on BIOS).
   - Adds a GRUB2 menu entry via `/etc/grub.d/42_hollow_star` and runs `update-grub` / `grub-mkconfig`.
   - Leaves all Linux/Windows partitions completely untouched and can be removed in one click.
2. **Persistent Dual-Boot (uses unallocated GPT space):**
   - Uses `>= 1.5 GiB` of unallocated space on a GPT disk to create two DeltaFS partitions
     (`1 GiB` `/system` + remaining `/user`, GPT Type GUID `44544853-5346-484F-9A21-5C7E103BD46F`).
   - Copies the system files from the verified release image and configures GRUB2 to boot directly
     into the installed system (Hollow Star OS mounts the existing EFI System Partition as `/boot`).
3. **One-Click Uninstall:**
   - Removes `/etc/grub.d/42_hollow_star`, deletes `/boot/hollow-star/` and `/boot/efi/hollow-star/`,
     and refreshes GRUB2.

## Security

Every GitHub download verifies the Ed25519 signature of `sums` against Hollow Star OS's official
public keys and verifies the SHA-256 checksum of both `kernel-x86_64.elf` and `live-x86_64.img.gz`
before touching `/boot` or GRUB2.

## Building the AppImage (on Linux)

```bash
tools/linux-installer/build-appimage.sh
# -> target/HollowStarOS-Installer-x86_64.AppImage
```

You can also run the installer directly without packaging:

```bash
python3 tools/linux-installer/installer.py          # GUI (auto-falls back to CLI)
python3 tools/linux-installer/installer.py --cli    # Terminal mode
python3 tools/linux-installer/installer.py --uninstall
```
