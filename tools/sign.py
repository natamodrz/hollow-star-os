#!/usr/bin/env python3
"""Signs drivers, packages and updates of Hollow Star OS with Ed25519 (RFC 8032).

  sign.py keygen [name]              makes a private key and prints the public one
  sign.py public                     prints the public key
  sign.py sums <file>                signs the list of an update (`sums`)
  sign.py catalog <file>             signs a driver catalog (`catalog.txt`)
  sign.py driver <Name.dkex>         writes <Name.dkex>/Signature for its Info and exec
  sign.py package <file.hspkg>       signs a package (hspkg.py pack does it too)
  sign.py verify <file or folder>    shows who signed one of them
  sign.py find                       prints the path of the private key, if there is one

The private key is a file outside of the repository, $DELTA_SIGN_KEY or ~/.hollow-star/signing.key.
Only its owner may read it. Without one, hspkg.py and delta.sh make everything unsigned.
Which public keys the system trusts is in userland/guardian/src/signed.rs.

A signature is the last line of a text, and covers the kind of text and all lines before it:

  signature=<public key> <signature>
"""

import hashlib
import os
import secrets
import struct
import sys

P = 2**255 - 19
ORDER = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, P - 2, P) % P
ROOT = pow(2, (P - 1) // 4, P)
MARK = "signature="
MAGIC = b"HSPKG\0\x01\0"


def recover(y, odd):
    """x of the point with this y, or None."""
    u, v = (y * y - 1) % P, (D * y * y + 1) % P
    x = u * pow(v, 3, P) * pow(u * pow(v, 7, P), (P - 5) // 8, P) % P
    if (v * x * x - u) % P:
        x = x * ROOT % P
    if (v * x * x - u) % P or (x == 0 and odd):
        return None
    return P - x if x & 1 != odd else x


BASE_Y = 4 * pow(5, P - 2, P) % P
BASE = (recover(BASE_Y, 0), BASE_Y, 1, recover(BASE_Y, 0) * BASE_Y % P)
ZERO = (0, 1, 1, 0)


def plus(p, q):
    a = (p[1] - p[0]) * (q[1] - q[0]) % P
    b = (p[1] + p[0]) * (q[1] + q[0]) % P
    c = 2 * p[3] * q[3] * D % P
    d = 2 * p[2] * q[2] % P
    e, f, g, h = b - a, d - c, d + c, b + a
    return e * f % P, g * h % P, f * g % P, e * h % P


def times(n, p):
    out = ZERO
    while n:
        if n & 1:
            out = plus(out, p)
        p = plus(p, p)
        n >>= 1
    return out


def write_point(p):
    one = pow(p[2], P - 2, P)
    x, y = p[0] * one % P, p[1] * one % P
    return (y | (x & 1) << 255).to_bytes(32, "little")


def read_point(data):
    n = int.from_bytes(data, "little")
    y, odd = n & (2**255 - 1), n >> 255
    x = recover(y, odd) if y < P else None
    return None if x is None else (x, y, 1, x * y % P)


def number(*parts):
    return int.from_bytes(hashlib.sha512(b"".join(parts)).digest(), "little")


def expand(seed):
    digest = hashlib.sha512(seed).digest()
    n = int.from_bytes(digest[:32], "little")
    return n & (2**254 - 8) | 2**254, digest[32:]


def public_of(seed):
    return write_point(times(expand(seed)[0], BASE))


def sign(seed, message):
    secret, prefix = expand(seed)
    public = write_point(times(secret, BASE))
    r = number(prefix, message) % ORDER
    point = write_point(times(r, BASE))
    k = number(point, public, message)
    return point + ((r + k * secret) % ORDER).to_bytes(32, "little")


def is_valid(public, message, signature):
    author, point = read_point(public), read_point(signature[:32])
    s = int.from_bytes(signature[32:], "little")
    if author is None or point is None or len(signature) != 64 or s >= ORDER:
        return False
    k = number(signature[:32], public, message) % ORDER
    return write_point(times(s, BASE)) == write_point(plus(point, times(k, author)))


def key_file():
    return os.environ.get("DELTA_SIGN_KEY") or os.path.expanduser("~/.hollow-star/signing.key")


def read_key():
    """The private key, or None if this computer has none."""
    path = key_file()
    try:
        mode = os.stat(path).st_mode
    except FileNotFoundError:
        return None
    if mode & 0o077:
        sys.exit(f"sign: others may read {path}. Run: chmod 600 {path}")
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("ed25519 "):
                seed = bytes.fromhex(line.split()[1])
                if len(seed) == 32:
                    return seed
    sys.exit(f"sign: {path} is no private key")


def message(kind, body):
    """What is signed. The kind keeps a signature from being used for something else."""
    return f"Hollow Star OS {kind}\n".encode() + body


def split(text):
    """The text without its signature, and the rest of that line."""
    start = text.rfind(f"\n{MARK}".encode()) + 1
    if start == 0:
        return text, None
    return text[:start], text[start + len(MARK):].decode().split()


def sign_text(kind, text, seed):
    body = split(text)[0]
    if not body.endswith(b"\n"):
        body += b"\n"
    made = sign(seed, message(kind, body))
    return body + f"{MARK}{public_of(seed).hex()} {made.hex()}\n".encode()


def driver_text(bundle, info, program):
    """What the signature of a driver covers."""
    lines = [f"driver={bundle}"]
    for name, data in (("Info", info), ("exec", program)):
        lines.append(f"file={len(data)} {hashlib.sha256(data).hexdigest()} {name}")
    return ("\n".join(lines) + "\n").encode()


def read_file(*parts):
    with open(os.path.join(*parts), "rb") as f:
        return f.read()


def write_file(path, data):
    with open(path, "wb") as f:
        f.write(data)


def package_parts(data, path):
    if data[:8] != MAGIC:
        sys.exit(f"sign: {path} is no package")
    end = 12 + struct.unpack("<I", data[8:12])[0]
    return data[12:end], data[end:]


def package(manifest, contents):
    return MAGIC + struct.pack("<I", len(manifest)) + manifest + contents


def needed_key():
    seed = read_key()
    if seed is None:
        sys.exit(f"sign: no private key at {key_file()} (see: sign.py keygen)")
    return seed


def keygen(name):
    path = key_file()
    seed = secrets.token_bytes(32)
    os.makedirs(os.path.dirname(path) or ".", mode=0o700, exist_ok=True)
    try:
        # Never replaces a key, and nobody else can read it at any time.
        handle = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except FileExistsError:
        sys.exit(f"sign: {path} is already there")
    with os.fdopen(handle, "w", encoding="utf-8") as f:
        f.write(f"# Signs Hollow Star OS ({name}). Never copy or commit this file.\n")
        f.write(f"ed25519 {seed.hex()}\n")
    print(public_of(seed).hex())


def verify(path):
    if os.path.isdir(path):
        kind, text = "driver", read_file(path, "Signature")
        name = os.path.basename(os.path.abspath(path))
        if split(text)[0] != driver_text(name, read_file(path, "Info"), read_file(path, "exec")):
            sys.exit(f"{path}: the driver is not the one that was signed")
    else:
        text = read_file(path)
        kind = "package" if text[:8] == MAGIC else "update"
        if kind == "package":
            text = package_parts(text, path)[0]
    body, line = split(text)
    if line is None:
        sys.exit(f"{path}: not signed")
    public, signature = map(bytes.fromhex, line)
    if not is_valid(public, message(kind, body), signature):
        if kind == "update" and is_valid(public, message("catalog", body), signature):
            kind = "catalog"
        else:
            sys.exit(f"{path}: wrong signature")
    print(f"{path}: signed by {public.hex()} ({kind})")


def main():
    command, rest = (sys.argv[1:2] or [""])[0], sys.argv[2:]
    if command == "keygen" and len(rest) < 2:
        keygen("".join(rest) or "own key")
    elif command == "public" and not rest:
        print(public_of(needed_key()).hex())
    elif command == "find" and not rest:
        if read_key() is None:
            sys.exit(1)
        print(key_file())
    elif command == "sums" and len(rest) == 1:
        write_file(rest[0], sign_text("update", read_file(rest[0]), needed_key()))
    elif command == "catalog" and len(rest) == 1:
        write_file(rest[0], sign_text("catalog", read_file(rest[0]), needed_key()))
    elif command == "driver" and len(rest) == 1:
        folder = rest[0]
        name = os.path.basename(os.path.abspath(folder))
        text = driver_text(name, read_file(folder, "Info"), read_file(folder, "exec"))
        write_file(os.path.join(folder, "Signature"), sign_text("driver", text, needed_key()))
    elif command == "package" and len(rest) == 1:
        manifest, contents = package_parts(read_file(rest[0]), rest[0])
        signed = sign_text("package", manifest, needed_key())
        write_file(rest[0], package(signed, contents))
    elif command == "verify" and len(rest) == 1:
        verify(rest[0])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
