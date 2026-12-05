#!/usr/bin/env python3
"""Starts computers of the local network with Hollow Star OS through iPXE, over HTTP.

Run it on any computer of the same network; nothing is installed there:

    ./delta.sh ipxe                                  # makes target/ipxe
    tools/ipxe-server.py target/ipxe --fetch         # once: downloads iPXE from boot.ipxe.org
    sudo tools/ipxe-server.py target/ipxe            # ports 67, 69 and 4011 need root

How a computer starts:
1. Its network card asks for an address (PXE). The router answers as always; this server only
   adds which file to load (proxyDHCP), so nothing changes for other devices.
2. Cards without iPXE get iPXE over TFTP: undionly.kpxe (BIOS), ipxe.efi (UEFI, 64 or 32 bit).
3. iPXE asks again and gets http://<this computer>:<port>/boot.ipxe, a menu that loads the
   kernel and the live disk over HTTP, which is much faster than TFTP.

iPXE starts Multiboot kernels only on BIOS computers. UEFI computers, and BIOS computers that need
a graphics mode iPXE cannot set, use GRUB: put the files of `./delta.sh netboot` (core.0,
bootx64.efi, bootia32.efi and hollow-star/grub.cfg) into the same folder, and the menu offers it.
Virtual machines (QEMU) show the desktop either way.

Without root, `--http-only` serves only HTTP: then let the router (or QEMU with
`-netdev user,bootfile=http://<address>:<port>/boot.ipxe`) point iPXE to boot.ipxe.

`tools/ipxe-server.py --test` checks the answers and the menu without a network.
"""

import argparse
import functools
import http.server
import os
import socket
import sys
import threading
import time
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import netboot  # noqa: E402

# iPXE for computers whose card does not have it, by the architecture of option 93.
IPXE_FILES = {0: "undionly.kpxe", 6: "ipxe-i386.efi", 7: "ipxe.efi", 9: "ipxe.efi"}
DOWNLOADS = {
    "undionly.kpxe": "https://boot.ipxe.org/undionly.kpxe",
    "ipxe.efi": "https://boot.ipxe.org/x86_64-efi/ipxe.efi",
    "ipxe-i386.efi": "https://boot.ipxe.org/i386-efi/ipxe.efi",
}
PORT = 8080


def chooser(url):
    """Names iPXE for plain PXE cards and the menu for iPXE, which says so in option 77."""
    def choose(found, arch):
        if b"iPXE" in found.get(77, b"") or 175 in found:
            return url
        return IPXE_FILES.get(arch)
    return choose


def menu(base, folder):
    """The iPXE script. `base` is the HTTP address of the folder."""
    grub = any(os.path.exists(os.path.join(folder, f))
               for f in ("core.0", "bootx64.efi", "bootia32.efi"))
    lines = [
        "#!ipxe",
        f"set base {base}",
        "cpuid --ext 29 && set arch x86_64 || set arch x86",
        "iseq ${arch} x86_64 && set kernel kernel-x86_64.mb.elf || set kernel kernel-x86.elf",
        # Multiboot needs a BIOS; UEFI computers go to GRUB right away.
        "iseq ${platform} efi && goto grub ||",
        "menu Hollow Star OS",
        "item direct Hollow Star OS (${arch})",
        "item x86 Hollow Star OS, 32-bit",
    ]
    if grub:
        lines.append("item grub Boot menu of GRUB (graphics modes, all options)")
    lines += [
        "item shell iPXE command line",
        "choose --default direct --timeout 5000 target && goto ${target} || goto shell",
        ":x86",
        "set kernel kernel-x86.elf",
        "set arch x86",
        ":direct",
        "echo Loading the system...",
        "kernel ${base}/hollow-star/${kernel} || goto failed",
        "echo Loading the files...",
        "module ${base}/hollow-star/live-${arch}.img || goto failed",
        "boot || goto failed",
        ":grub",
    ]
    if grub:
        lines += [
            "iseq ${platform} efi && iseq ${buildarch} i386 && chain ${base}/bootia32.efi ||",
            "iseq ${platform} efi && chain ${base}/bootx64.efi ||",
            "chain ${base}/core.0 || goto failed",
        ]
    else:
        lines.append("echo This computer starts with UEFI: put the files of ./delta.sh netboot here.")
    lines += [
        ":failed",
        "echo Starting failed. Type 'exit' to try the next device, or 'reboot'.",
        ":shell",
        "shell",
    ]
    return "\n".join(lines) + "\n"


class Files(http.server.SimpleHTTPRequestHandler):
    """Read-only files of the folder, and the menu."""

    script = b""
    log = staticmethod(print)

    def do_GET(self):
        if self.path.split("?")[0] == "/boot.ipxe":
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(self.script)))
            self.end_headers()
            self.wfile.write(self.script)
            self.log(f"{self.client_address[0]} gets the menu")
            return
        super().do_GET()

    def list_directory(self, path):
        self.send_error(403)

    def log_message(self, format, *args):
        if "GET /hollow-star/" in (args[0] if args else ""):
            self.log(f"{self.client_address[0]} {args[0]}")


def fetch(folder):
    for name, url in DOWNLOADS.items():
        target = os.path.join(folder, name)
        if os.path.exists(target):
            continue
        print(f"Downloading {url}")
        with urllib.request.urlopen(url, timeout=60) as response:
            data = response.read()
        with open(target, "wb") as f:
            f.write(data)
    print(f"iPXE is in {folder}")


def test():
    url = "http://192.168.1.2:8080/boot.ipxe"
    choose = chooser(url)
    reply, name = netboot.answer(netboot.request(0), "192.168.1.2", choose)
    assert name == "undionly.kpxe" and reply[108:121] == b"undionly.kpxe"
    assert netboot.answer(netboot.request(7), "192.168.1.2", choose)[1] == "ipxe.efi"
    ipxe = netboot.request(0)[:-1] + bytes([77, 4]) + b"iPXE" + bytes([255])
    reply, name = netboot.answer(ipxe, "192.168.1.2", choose)
    assert name == url and netboot.options(reply)[67] == url.encode()
    script = menu("http://x:1", os.path.dirname(os.path.abspath(__file__)))
    assert script.startswith("#!ipxe\n") and "module ${base}/hollow-star/live-${arch}.img" in script
    assert "item grub" not in script
    print("ipxe-server: all tests passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("folder", nargs="?", help="files to start, from ./delta.sh ipxe")
    parser.add_argument("--address", help="address of this computer (found when left out)")
    parser.add_argument("--port", type=int, default=PORT, help=f"HTTP port (default {PORT})")
    parser.add_argument("--bind", default="", help="listen only on this address (HTTP)")
    parser.add_argument("--http-only", action="store_true", help="no proxyDHCP and TFTP (no root)")
    parser.add_argument("--fetch", action="store_true", help="download iPXE into the folder")
    parser.add_argument("--test", action="store_true", help="check the answers and stop")
    arguments = parser.parse_args()
    if arguments.test:
        return test()
    if not arguments.folder or not os.path.isdir(arguments.folder):
        parser.error("the folder from ./delta.sh ipxe is needed")
    if arguments.fetch:
        return fetch(arguments.folder)
    server = arguments.address or netboot.own_address()
    url = f"http://{server}:{arguments.port}"
    lock = threading.Lock()

    def log(text):
        with lock:
            print(time.strftime("%H:%M:%S"), text, flush=True)

    Files.script = menu(url, arguments.folder).encode()
    Files.log = staticmethod(log)
    handler = functools.partial(Files, directory=arguments.folder)
    web = http.server.ThreadingHTTPServer((arguments.bind, arguments.port), handler)
    jobs = [(web.serve_forever, ())]
    if not arguments.http_only:
        missing = [f for f in set(IPXE_FILES.values())
                   if not os.path.exists(os.path.join(arguments.folder, f))]
        if missing:
            log(f"Missing {', '.join(sorted(missing))}: run with --fetch once, or cards without "
                "iPXE cannot start")
        try:
            sockets = [netboot.bound(67), netboot.bound(4011), netboot.bound(69)]
        except PermissionError:
            sys.exit("ipxe-server: ports 67, 69 and 4011 need root (sudo), or use --http-only")
        except OSError as error:
            sys.exit(f"ipxe-server: {error}. Is another DHCP or TFTP server running here?")
        choose = chooser(url + "/boot.ipxe")
        jobs += [
            (netboot.serve_dhcp, (sockets[0], 67, server, log, choose)),
            (netboot.serve_dhcp, (sockets[1], 4011, server, log, choose)),
            (netboot.serve_tftp, (sockets[2], arguments.folder, log)),
        ]
    for job, args in jobs:
        threading.Thread(target=job, args=args, daemon=True).start()
    log(f"Serving {arguments.folder} at {url}/boot.ipxe. Start a computer from the network; "
        "Ctrl+C ends.")
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
