#!/usr/bin/env python3
"""Makes sound themes (.stheme) for Hollow Star OS.

  stheme.py pack <folder> [theme.stheme] [--set exclamation=file.wav ...]
  stheme.py list <theme.stheme>
  stheme.py unpack <theme.stheme> <folder>

`pack` recognizes the sounds by the names of the WAV files, for example "Exclamation.wav" or
"SSCriticalStop.wav". `--set` chooses a file for a sound, and `--set exclamation=` leaves it out.
"""

import argparse
import array
import io
import re
import struct
import sys
import wave
from pathlib import Path

MAGIC = b"HSTHEME1"
# Name of at most 16 bytes, place and length.
ENTRY = struct.Struct("<16sII")
MAX_BYTES = 8 * 1024 * 1024
QUIET = 40

# Each sound with the endings of file names that mean it, best ones first.
SOUNDS = {
    "startup": ["startup", "windowsstart", "start", "logon"],
    "shutdown": ["shutdown", "windowsexit", "exit", "logoff"],
    "error": ["criticalstop", "error", "critical", "hand"],
    "exclamation": ["exclamation", "warning"],
    "asterisk": ["asterisk", "information", "balloon", "ballon", "notify"],
    "question": ["question"],
    "default": ["default", "ding", "beep", "notice"],
    "trash": ["trash", "recycle"],
    "folder": ["folder", "navigating", "navigate", "navigation"],
    "menu": ["menupopup", "menu"],
    "command": ["command"],
    "open": ["open"],
    "close": ["close"],
    "minimize": ["minimize"],
    "maximize": ["maximize"],
    "restore": ["restore", "restoredown", "restoreup"],
    "connect": ["connect", "hardwareinsert", "deviceconnect"],
    "logon": ["logon"],
    "logoff": ["logoff"],
    "disconnect": ["disconnect", "hardwareremove", "devicedisconnect"],
}


def find(sound, files):
    """The file that fits best. Short names win, because others are often variants."""
    plain = {file: re.sub(r"[^a-z]", "", file.stem.lower()) for file in files}
    for ending in SOUNDS[sound]:
        found = [f for f in files if plain[f].endswith(ending)]
        if sound == "connect":
            found = [f for f in found if "disconnect" not in plain[f]]
        if found:
            return min(found, key=lambda f: (len(f.name), f.name))
    return None


def samples_of(data, width):
    """Samples of 16 bits."""
    if width == 1:
        return array.array("h", ((byte - 128) * 256 for byte in data))
    # Little-endian: the upper two bytes hold the most important bits.
    high = bytearray(len(data) // width * 2)
    high[0::2], high[1::2] = data[width - 2 :: width], data[width - 1 :: width]
    samples = array.array("h", bytes(high))
    if sys.byteorder == "big":
        samples.byteswap()
    return samples


def convert(path):
    """The sound as WAV data that the system understands, without silence at its ends."""
    with wave.open(str(path), "rb") as file:
        channels, width, rate, count = file.getparams()[:4]
        samples = samples_of(file.readframes(count), width)
    tracks = [samples[i::channels] for i in range(min(channels, 2))]
    while rate > 48000:
        tracks = [track[::2] for track in tracks]
        rate //= 2
    if len(tracks) == 2 and tracks[0] == tracks[1]:
        tracks.pop()
    loud = [i for track in tracks for i, value in enumerate(track) if abs(value) > QUIET]
    if not loud:
        raise ValueError("only silence")
    tracks = [track[min(loud) : max(loud) + 1] for track in tracks]
    mixed = array.array("h", bytes(2 * sum(map(len, tracks))))
    for i, track in enumerate(tracks):
        mixed[i :: len(tracks)] = track
    if sys.byteorder == "big":
        mixed.byteswap()
    result = io.BytesIO()
    with wave.open(result, "wb") as file:
        file.setparams((len(tracks), 2, rate, 0, "NONE", ""))
        file.writeframes(mixed.tobytes())
    return result.getvalue()


def pack(args):
    folder = Path(args.folder)
    files = sorted(f for f in folder.iterdir() if f.suffix.lower() == ".wav")
    chosen = {sound: find(sound, files) for sound in SOUNDS}
    for choice in args.set:
        sound, _, name = choice.partition("=")
        if sound not in SOUNDS:
            sys.exit(f"Unknown sound '{sound}'. Known: {', '.join(SOUNDS)}")
        # Relative to the folder, or any other path.
        path = folder / name if (folder / name).is_file() else Path(name)
        chosen[sound] = path if name else None
    sounds = {}
    for sound, file in chosen.items():
        if file is None:
            print(f"  {sound:12} -")
            continue
        try:
            sounds[sound] = convert(file)
        except (ValueError, EOFError, OSError, wave.Error) as error:
            print(f"  {sound:12} - ({file.name}: {error})")
            continue
        print(f"  {sound:12} {file.name}")
    if not sounds:
        sys.exit("No sounds found.")
    unused = [f.name for f in files if f not in chosen.values()]
    if unused:
        print("  Not used:", ", ".join(unused))

    table, data, places = b"", b"", {}
    start = len(MAGIC) + 4 + ENTRY.size * len(sounds)
    for sound, content in sounds.items():
        # The same sound may have several names.
        if content not in places:
            places[content] = start + len(data)
            # Samples must start at even places.
            data += content + bytes(-len(content) % 4)
        table += ENTRY.pack(sound.encode(), places[content], len(content))
    theme = MAGIC + struct.pack("<I", len(sounds)) + table + data
    if len(theme) > MAX_BYTES:
        sys.exit(f"The theme has {len(theme)} bytes, but only {MAX_BYTES} fit.")
    target = Path(args.theme or f"{folder.resolve().name}.stheme")
    target.write_bytes(theme)
    print(f"{target}: {len(sounds)} sounds, {len(theme) // 1024} KiB")


def read(path):
    theme = Path(path).read_bytes()
    if theme[:8] != MAGIC:
        sys.exit(f"{path} is not a sound theme.")
    for i in range(struct.unpack_from("<I", theme, 8)[0]):
        name, start, length = ENTRY.unpack_from(theme, 12 + i * ENTRY.size)
        name = name.rstrip(b"\0").decode("ascii", "replace")
        yield name, theme[start : start + length]


def show(args):
    for name, content in read(args.theme):
        with wave.open(io.BytesIO(content)) as file:
            seconds = file.getnframes() / file.getframerate()
        print(f"  {name:12} {seconds:5.1f} s  {len(content) // 1024:5} KiB")


def unpack(args):
    folder = Path(args.folder)
    folder.mkdir(parents=True, exist_ok=True)
    for name, content in read(args.theme):
        # The theme may come from anywhere, so its names must not choose other folders.
        if name in SOUNDS:
            (folder / f"{name}.wav").write_bytes(content)
            print(folder / f"{name}.wav")


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    commands = parser.add_subparsers(required=True)
    command = commands.add_parser("pack")
    command.add_argument("folder")
    command.add_argument("theme", nargs="?")
    command.add_argument("--set", action="append", default=[], metavar="SOUND=FILE")
    command.set_defaults(run=pack)
    command = commands.add_parser("list")
    command.add_argument("theme")
    command.set_defaults(run=show)
    command = commands.add_parser("unpack")
    command.add_argument("theme")
    command.add_argument("folder")
    command.set_defaults(run=unpack)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
