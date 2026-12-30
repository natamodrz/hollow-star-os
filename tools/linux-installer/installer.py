#!/usr/bin/env python3
"""Hollow Star OS — Linux Dual-Boot Installer (GUI + CLI, AppImage-ready).

Installs Hollow Star OS alongside an existing Linux system using GRUB2 — no USB stick or CD/DVD
required. Supports:
  1. Live Dual-Boot (zero repartitioning; boots kernel + live-x86_64.img.gz directly from GRUB2)
  2. Persistent Dual-Boot (creates DeltaFS /system + /user partitions in unallocated GPT space)
  3. One-click Uninstall (removes /etc/grub.d/42_hollow_star and /boot/hollow-star)

Every online download is verified with Ed25519 against Hollow Star OS's official public keys
(same trust model as `userland/guardian/src/signed.rs` and `tools/sign.py`).
"""

import argparse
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

# Official Hollow Star OS Ed25519 public keys (matches userland/guardian/src/signed.rs).
OFFICIAL_KEYS = {
    "3164c567ce52e20fa047d4c44d04e9c8c062b61d1faee359adc7e6df4718729a",
    "f7ca2546abd20ddf6da84d24ac8ed84dda16fea2f7cae8e1eaa252dcfd591f23",
}

GITHUB_RELEASES_API = "https://api.github.com/repos/natamodrz/hollow-star-os/releases?per_page=10"
GITHUB_DOWNLOAD_BASE = "https://github.com/natamodrz/hollow-star-os/releases/download"
GRUB_SCRIPT = "/etc/grub.d/42_hollow_star"
GPT_DELTAFS_GUID = "44544853-5346-484F-9A21-5C7E103BD46F"

IS_PL = os.environ.get("LANG", "").lower().startswith("pl")


def tr(en, pl):
    return pl if IS_PL else en


# Locate sign.py (bundled beside installer.py in AppImage, or in ../sign.py in repo).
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


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(131072), b""):
            h.update(chunk)
    return h.hexdigest().lower()


def fetch_latest_release():
    """Returns (tag, version) of the latest release on GitHub that has kernel + live image."""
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
        if "sums" in assets and "kernel-x86_64.elf" in assets and "live-x86_64.img.gz" in assets:
            tag = rel["tag_name"]
            return tag, tag.lstrip("v"), assets
    raise RuntimeError(tr("No signed release with x86_64 boot files found.", "Nie znaleziono podpisanego wydania z plikami x86_64."))


def download_file(url, dest, progress=None):
    req = urllib.request.Request(url, headers={"User-Agent": "HollowStarOS-Linux-Installer/1.0"})
    with urllib.request.urlopen(req, timeout=60) as resp, open(dest, "wb") as out:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        while True:
            chunk = resp.read(65536)
            if not chunk:
                break
            out.write(chunk)
            done += len(chunk)
            if progress and total > 0:
                progress(done, total)


def prepare_boot_files(source_mode, local_path, work_dir, log):
    """Downloads (and verifies) or extracts kernel-x86_64.elf and live-x86_64.img.gz into work_dir."""
    kernel_dst = os.path.join(work_dir, "kernel-x86_64.elf")
    live_dst = os.path.join(work_dir, "live-x86_64.img.gz")
    version_dst = os.path.join(work_dir, "version")

    if source_mode == "github":
        log(tr("Checking latest Hollow Star OS release on GitHub…", "Sprawdzanie najnowszego wydania Hollow Star OS na GitHubie…"))
        tag, ver, assets = fetch_latest_release()
        log(tr(f"Found release {tag}. Verifying Ed25519 signature…", f"Znaleziono wydanie {tag}. Weryfikacja podpisu Ed25519…"))
        sums_path = os.path.join(work_dir, "sums")
        download_file(assets["sums"], sums_path)
        with open(sums_path, "rb") as f:
            digests = verify_sums_text(f.read())
        log(tr("Signature OK (Hollow Star OS official key).", "Podpis poprawny (oficjalny klucz Hollow Star OS)."))

        for fname, dst in (("kernel-x86_64.elf", kernel_dst), ("live-x86_64.img.gz", live_dst)):
            log(tr(f"Downloading {fname}…", f"Pobieranie {fname}…"))
            download_file(assets[fname], dst)
            if fname in digests:
                got = sha256_file(dst)
                if got != digests[fname]:
                    raise RuntimeError(f"SHA-256 mismatch for {fname}!")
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
        # Extract using bsdtar or 7z if available, else mount loop (requires root).
        log(tr(f"Extracting boot files from {local_path}…", f"Wypakowywanie plików startowych z {local_path}…"))
        if shutil.which("bsdtar"):
            subprocess.check_call(
                ["bsdtar", "-xf", local_path, "-C", work_dir, "--strip-components=1",
                 "hollow-star/kernel-x86_64.elf", "hollow-star/live-x86_64.img.gz"]
            )
        elif shutil.which("7z"):
            subprocess.check_call(
                ["7z", "e", "-y", f"-o{work_dir}", local_path,
                 "hollow-star/kernel-x86_64.elf", "hollow-star/live-x86_64.img.gz"],
                stdout=subprocess.DEVNULL,
            )
        else:
            raise RuntimeError(tr(
                "Please install `bsdtar` (libarchive-tools) or `p7zip`, or choose GitHub download.",
                "Zainstaluj `bsdtar` (libarchive-tools) lub `p7zip`, albo wybierz pobieranie z GitHuba.",
            ))
        with open(version_dst, "w", encoding="utf-8") as f:
            f.write("iso\n")
        return "iso"

    raise RuntimeError(f"Unknown source mode: {source_mode}")


def detect_boot_target():
    """Chooses where to store `/hollow-star/` files so GRUB2 can read them reliably.

    Returns (host_dir, grub_prefix, mountpoint, uuid, is_uefi).
    Prefers `/boot/efi/hollow-star` on UEFI (FAT32 ESP is always readable by GRUB2 and by Hollow
    Star OS as `/boot`), falling back to `/boot/hollow-star`.
    """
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


def find_free_gpt_regions():
    """Lists unallocated regions >= 1.5 GiB on GPT disks via `sfdisk --list-free`."""
    regions = []
    if not shutil.which("lsblk") or not shutil.which("sfdisk"):
        return regions
    lsblk = subprocess.run(
        ["lsblk", "-dnpo", "NAME,TYPE,PTTYPE,SIZE,MODEL"],
        capture_output=True,
        text=True,
    )
    if lsblk.returncode != 0:
        return regions
    for line in lsblk.stdout.splitlines():
        parts = line.split(None, 4)
        if len(parts) < 4:
            continue
        dev, dtype, pttype, size_str = parts[0], parts[1], parts[2], parts[3]
        model = parts[4].strip() if len(parts) > 4 else ""
        if dtype != "disk" or pttype != "gpt":
            continue
        sf = subprocess.run(["sfdisk", "-J", "--list-free", dev], capture_output=True, text=True)
        if sf.returncode != 0:
            continue
        try:
            data = json.loads(sf.stdout)
        except json.JSONDecodeError:
            continue
        sector_size = int(data.get("free", {}).get("sectorsize", 512))
        for item in data.get("free", {}).get("free", []):
            sectors = int(item.get("size", 0))
            mib = (sectors * sector_size) // (1024 * 1024)
            if mib >= 1536:
                regions.append({
                    "disk": dev,
                    "model": model or os.path.basename(dev),
                    "start": int(item["start"]),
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


def extract_live_deltafs_partitions(live_gz_path, sys_dev, user_dev):
    """Copies the `/system` and `/user` DeltaFS partitions from `live-x86_64.img.gz` onto the
    newly created GPT DeltaFS partitions (`sys_dev`, `user_dev`)."""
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
            if len(parts) < 2:
                raise RuntimeError("Live image does not contain both DeltaFS /system and /user partitions.")

            for (offset, length), target_dev in zip(parts[:2], (sys_dev, user_dev)):
                img.seek(offset)
                left = length
                with open(target_dev, "wb") as out:
                    while left > 0:
                        chunk = img.read(min(1024 * 1024, left))
                        if not chunk:
                            break
                        out.write(chunk)
                        left -= len(chunk)
                    out.flush()
                    os.fsync(out.fileno())
    finally:
        if os.path.exists(raw_img):
            os.unlink(raw_img)


def create_deltafs_partitions(disk, start_sector, total_mib):
    """Appends two GPT DeltaFS partitions (1024 MiB /system + remaining /user) in free space."""
    sys_mib = 1024
    user_mib = total_mib - sys_mib
    if user_mib < 512:
        raise RuntimeError("Need at least 1536 MiB of free space for persistent dual-boot.")
    before = set(
        subprocess.check_output(["lsblk", "-lnpo", "NAME", disk], text=True).splitlines()
    )
    script = (
        f"start={start_sector}, size={sys_mib}M, type={GPT_DELTAFS_GUID}, name=\"HollowStar-System\"\n"
        f"size={user_mib}M, type={GPT_DELTAFS_GUID}, name=\"HollowStar-User\"\n"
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
        sys_dev, user_dev = create_deltafs_partitions(args.disk, args.start_sector, args.size_mib)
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
    cmd = [sys.executable, os.path.abspath(__file__)] + extra_args
    if os.geteuid() == 0:
        subprocess.check_call(cmd)
    elif shutil.which("pkexec") and (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        subprocess.check_call(["pkexec"] + cmd)
    elif shutil.which("sudo"):
        subprocess.check_call(["sudo"] + cmd)
    else:
        raise RuntimeError("Neither pkexec nor sudo is available.")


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
    root.geometry("620x520")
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

    # Mode frame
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
        text=tr("Persistent Dual-Boot (uses >= 1.5 GiB unallocated GPT space for /system + /user)", "Pełny Dual-Boot (używa >= 1,5 GiB wolnego miejsca GPT na /system + /user)"),
        variable=mode_var,
        value="persistent",
        bg=PANEL,
        fg=TEXT,
        selectcolor=BG,
        activebackground=PANEL,
        activeforeground=TEXT,
    ).pack(anchor="w", pady=2)

    # Source frame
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

    # Log box
    log_box = tk.Text(root, height=8, bg=PANEL, fg=TEXT, font=("Monospace", 9), relief="flat", padx=8, pady=6)
    log_box.pack(fill="both", expand=True, padx=20, pady=8)

    def log(msg):
        root.after(0, lambda: (log_box.insert("end", msg + "\n"), log_box.see("end")))

    # Buttons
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
                if mode == "persistent":
                    regions = find_free_gpt_regions()
                    if not regions:
                        raise RuntimeError(tr(
                            "No unallocated GPT space >= 1.5 GiB found. Shrink a partition in GParted first, or use Live Dual-Boot.",
                            "Nie znaleziono wolnego miejsca GPT >= 1,5 GiB. Zmniejsz partycję w GParted albo użyj Live Dual-Boot.",
                        ))
                    region = regions[0]
                    log(tr(
                        f"Using {region['mib']} MiB free space on {region['disk']} ({region['model']}).",
                        f"Użycie {region['mib']} MiB wolnego miejsca na {region['disk']} ({region['model']}).",
                    ))

                with tempfile.TemporaryDirectory(prefix="hsos-stage-") as work:
                    ver = prepare_boot_files(src, local_path, work, log)
                    log(tr("Applying GRUB2 dual-boot configuration (password required)…", "Konfigurowanie GRUB2 dual-boot (wymagane hasło)…"))
                    cmd = ["--apply-install", "--mode", mode, "--staged", work]
                    if region:
                        cmd += ["--disk", region["disk"], "--start-sector", str(region["start"]), "--size-mib", str(min(region["mib"], 16384))]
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
    # Internal privileged entrypoints:
    parser.add_argument("--apply-install", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--apply-uninstall", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--staged", default="", help=argparse.SUPPRESS)
    parser.add_argument("--disk", default="", help=argparse.SUPPRESS)
    parser.add_argument("--start-sector", type=int, default=0, help=argparse.SUPPRESS)
    parser.add_argument("--size-mib", type=int, default=0, help=argparse.SUPPRESS)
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
        ver = prepare_boot_files(args.source, args.path, work, print)
        cmd = ["--apply-install", "--mode", args.mode, "--staged", work]
        if args.mode == "persistent":
            regions = find_free_gpt_regions()
            if not regions:
                sys.exit("No unallocated GPT space >= 1.5 GiB found.")
            r = regions[0]
            cmd += ["--disk", r["disk"], "--start-sector", str(r["start"]), "--size-mib", str(min(r["mib"], 16384))]
        run_privileged(cmd)
        print(f"Hollow Star OS ({ver}) dual-boot installed! Reboot and pick it in GRUB2.")


if __name__ == "__main__":
    main()
