#!/usr/bin/env python3
"""Lets computers on the local network start Hollow Star OS without a USB stick.

Run it on a computer of the same network (as root, for ports 67, 69 and 4011):

    sudo tools/netboot.py target/netboot

It only answers computers that start from the network (PXE). The router still gives all
addresses, so nothing changes for other devices. The answer names a boot file for the BIOS or
UEFI of the computer, which is then read with TFTP from the folder. `./delta.sh netboot` makes
that folder. Nothing can be written to it.

`tools/netboot.py --test` checks the answers without a network.
"""

import argparse
import os
import socket
import struct
import sys
import threading
import time

MAGIC = b"\x63\x82\x53\x63"
# Kinds of DHCP messages.
DISCOVER, OFFER, REQUEST, ACK = 1, 2, 3, 5
# Files by the processor architecture that the computer reports (option 93).
BOOT_FILES = {0: "core.0", 6: "bootia32.efi", 7: "bootx64.efi", 9: "bootx64.efi"}
TFTP_BLOCK = 512
TFTP_MOST_BLOCK = 1456
TFTP_TRIES = 5
TFTP_WAIT = 1.0


def options(packet):
    """Options of a DHCP packet, by number."""
    found, place = {}, 240
    while place < len(packet):
        code = packet[place]
        if code == 255:
            break
        if code == 0:
            place += 1
            continue
        length = packet[place + 1]
        found[code] = packet[place + 2:place + 2 + length]
        place += 2 + length
    return found


def answer(packet, server, choose=None):
    """The answer of a proxy for a PXE request, or None if it is not one. `choose(options, arch)`
    names the boot file instead of BOOT_FILES (tools/ipxe-server.py)."""
    if len(packet) < 240 or packet[0] != 1 or packet[236:240] != MAGIC:
        return None
    found = options(packet)
    kind = found.get(53, b"\0")[0]
    if kind not in (DISCOVER, REQUEST) or not found.get(60, b"").startswith(b"PXEClient"):
        return None
    arch = struct.unpack(">H", found[93][:2])[0] if len(found.get(93, b"")) >= 2 else 0
    name = choose(found, arch) if choose else BOOT_FILES.get(arch)
    if name is None:
        return None
    reply = bytearray(240)
    reply[0] = 2
    reply[1:3] = packet[1:3]
    reply[4:8] = packet[4:8]
    reply[10:12] = packet[10:12]
    reply[20:24] = socket.inet_aton(server)
    reply[28:44] = packet[28:44]
    reply[108:108 + len(name)] = name.encode()
    reply[236:240] = MAGIC

    def add(code, value):
        reply.extend(bytes([code, len(value)]) + value)

    add(53, bytes([OFFER if kind == DISCOVER else ACK]))
    add(54, socket.inet_aton(server))
    add(60, b"PXEClient")
    if 97 in found:
        add(97, found[97])
    # Take the boot file of this answer, without asking boot servers.
    add(43, bytes([6, 1, 8, 255]))
    add(66, server.encode())
    add(67, name.encode())
    reply.append(255)
    return bytes(reply), name


def bound(port, host=""):
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    sock.bind((host, port))
    return sock


def serve_dhcp(sock, port, server, log, choose=None):
    while True:
        packet, (address, client_port) = sock.recvfrom(1500)
        result = answer(packet, server, choose)
        if result is None:
            continue
        reply, name = result
        mac = packet[28:34].hex(":")
        log(f"{mac} gets {name}")
        # Computers without an address only hear broadcasts.
        target = address if address != "0.0.0.0" and port == 4011 else "255.255.255.255"
        sock.sendto(reply, (target, client_port if port == 4011 else 68))


def tftp_options(request):
    parts = request[2:].split(b"\0")
    name, fields = parts[0].decode(errors="replace"), parts[2:]
    asked = {}
    for key, value in zip(fields[::2], fields[1::2]):
        asked[key.decode(errors="replace").lower()] = value.decode(errors="replace")
    return name, asked


def safe_path(root, name):
    path = os.path.realpath(os.path.join(root, name.lstrip("/")))
    inside = path.startswith(os.path.realpath(root) + os.sep)
    return path if inside and os.path.isfile(path) else None


def send_file(root, request, client, log):
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(TFTP_WAIT)
    sock.bind(("", 0))
    name, asked = tftp_options(request)
    path = safe_path(root, name)
    if path is None:
        sock.sendto(struct.pack(">HH", 5, 1) + b"File not found\0", client)
        return
    data = open(path, "rb").read()
    block = TFTP_BLOCK
    accepted = {}
    if "blksize" in asked and asked["blksize"].isdigit():
        block = max(8, min(int(asked["blksize"]), TFTP_MOST_BLOCK))
        accepted["blksize"] = str(block)
    if "tsize" in asked:
        accepted["tsize"] = str(len(data))

    def exchange(packet, number):
        for _ in range(TFTP_TRIES):
            sock.sendto(packet, client)
            deadline = time.monotonic() + TFTP_WAIT
            while time.monotonic() < deadline:
                try:
                    reply, sender = sock.recvfrom(1500)
                except socket.timeout:
                    break
                if sender != client or len(reply) < 4:
                    continue
                code, got = struct.unpack(">HH", reply[:4])
                if code == 5:
                    return False
                if code == 4 and got == number & 0xFFFF:
                    return True
        return False

    if accepted:
        fields = b"".join(k.encode() + b"\0" + v.encode() + b"\0" for k, v in accepted.items())
        if not exchange(struct.pack(">H", 6) + fields, 0):
            return
    start = time.monotonic()
    count = len(data) // block + 1
    for number in range(1, count + 1):
        part = data[(number - 1) * block:number * block]
        if not exchange(struct.pack(">HH", 3, number & 0xFFFF) + part, number):
            log(f"{client[0]} stopped reading {name}")
            return
    seconds = max(time.monotonic() - start, 0.001)
    log(f"{client[0]} read {name} ({len(data) // 1024} KiB, {len(data) / seconds / 1e6:.1f} MB/s)")


def serve_tftp(sock, root, log):
    while True:
        request, client = sock.recvfrom(1500)
        if request[:2] == b"\0\1":
            threading.Thread(target=send_file, args=(root, request, client, log), daemon=True).start()
        else:
            sock.sendto(struct.pack(">HH", 5, 2) + b"Read only\0", client)


def own_address():
    """Address of this computer in the local network."""
    probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        probe.connect(("10.255.255.255", 1))
        return probe.getsockname()[0]
    finally:
        probe.close()


def request(arch, kind=DISCOVER):
    packet = bytearray(240)
    packet[0], packet[1], packet[2] = 1, 1, 6
    packet[4:8] = b"\x12\x34\x56\x78"
    packet[28:34] = bytes.fromhex("0200deadbeef")
    packet[236:240] = MAGIC
    packet += bytes([53, 1, kind, 60, 9]) + b"PXEClient"
    packet += bytes([93, 2]) + struct.pack(">H", arch) + bytes([255])
    return bytes(packet)


def test():
    server = "192.168.1.2"
    reply, name = answer(request(0), server)
    assert name == "core.0" and reply[0] == 2 and reply[4:8] == b"\x12\x34\x56\x78"
    assert options(reply)[53] == bytes([OFFER]) and reply[20:24] == socket.inet_aton(server)
    assert reply[108:114] == b"core.0"
    assert answer(request(7, REQUEST), server)[1] == "bootx64.efi"
    assert options(answer(request(6, REQUEST), server)[0])[53] == bytes([ACK])
    plain = request(0).replace(b"PXEClient", b"Other0000")
    assert answer(plain, server) is None, "only computers that start from the network"
    root = os.path.dirname(os.path.abspath(__file__))
    assert safe_path(root, "netboot.py") and not safe_path(root, "../Cargo.toml")

    # A real transfer over this computer.
    tftp = bound(0, "127.0.0.1")
    port = tftp.getsockname()[1]
    threading.Thread(target=serve_tftp, args=(tftp, root, lambda _: None), daemon=True).start()
    client = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    client.settimeout(3)
    client.sendto(b"\0\1netboot.py\0octet\0blksize\0001024\0tsize\0000\0", ("127.0.0.1", port))
    received, expected = b"", 0
    while True:
        packet, sender = client.recvfrom(2000)
        code, number = struct.unpack(">HH", packet[:4])
        if code == 6:
            assert b"blksize\0" + b"1024" in packet
            client.sendto(struct.pack(">HH", 4, 0), sender)
            continue
        assert code == 3 and number == expected + 1
        expected = number
        received += packet[4:]
        client.sendto(struct.pack(">HH", 4, number), sender)
        if len(packet) - 4 < 1024:
            break
    assert received == open(os.path.join(root, "netboot.py"), "rb").read()
    print("netboot: all tests passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("folder", nargs="?", help="files to start, from ./delta.sh netboot")
    parser.add_argument("--address", help="address of this computer (found when left out)")
    parser.add_argument("--test", action="store_true", help="check the answers and stop")
    arguments = parser.parse_args()
    if arguments.test:
        return test()
    if not arguments.folder or not os.path.isdir(arguments.folder):
        parser.error("the folder from ./delta.sh netboot is needed")
    server = arguments.address or own_address()
    lock = threading.Lock()

    def log(text):
        with lock:
            print(time.strftime("%H:%M:%S"), text, flush=True)

    try:
        sockets = [bound(67), bound(4011), bound(69)]
    except PermissionError:
        sys.exit("netboot: ports 67, 69 and 4011 need root (sudo)")
    except OSError as error:
        sys.exit(f"netboot: {error}. Is another DHCP or TFTP server running here?")
    jobs = [
        (serve_dhcp, (sockets[0], 67, server, log)),
        (serve_dhcp, (sockets[1], 4011, server, log)),
        (serve_tftp, (sockets[2], arguments.folder, log)),
    ]
    for job, args in jobs:
        threading.Thread(target=job, args=args, daemon=True).start()
    log(f"Serving {arguments.folder} at {server}. Start a computer from the network; Ctrl+C ends.")
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
