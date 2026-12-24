#!/usr/bin/env python3
"""Pack PNG files into a multi-size .ico with PNG-compressed frames.

Windows Vista+ supports PNG-compressed images inside .ico files, and
`LoadImageW` (which tray-icon's `Icon::from_path` uses) picks the frame
that matches the requested size — so the shell renders the tray icon at
its native size instead of downscaling one big bitmap.

Usage: pack-ico.py output.ico frame.png...

Frames are embedded verbatim, in the order given; each PNG must be square
(the tray-icon generator guarantees 8-bit RGBA squares).
"""

import struct
import sys
from pathlib import Path


def png_size(path: Path) -> tuple[int, int]:
    """Return (width, height) from a PNG's IHDR chunk."""
    data = path.read_bytes()
    if not data.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError(f"{path}: not a PNG file")
    # IHDR is the first chunk: length(4) + "IHDR"(4) + width(4) + height(4)
    width, height = struct.unpack(">II", data[16:24])
    return width, height


def pack(output: Path, frames: list[Path]) -> None:
    """Write `frames` (PNGs) into the ICO file `output`."""
    header = struct.pack("<HHH", 0, 1, len(frames))  # reserved, type=icon, count
    offset = 6 + 16 * len(frames)  # header + one directory entry per frame
    entries: list[bytes] = []
    payload = bytearray()
    for frame in frames:
        data = frame.read_bytes()
        width, height = png_size(frame)
        entries.append(
            struct.pack(
                # ICONDIRENTRY: width, height (0 means 256), color count,
                # reserved, planes, bit count, bytes in resource, offset.
                "<BBBBHHII",
                0 if width == 256 else width,
                0 if height == 256 else height,
                0,  # color count (0: truecolor PNG payload)
                0,  # reserved
                1,  # planes
                32,  # bits per pixel (RGBA)
                len(data),
                offset,
            )
        )
        payload += data
        offset += len(data)
    output.write_bytes(header + b"".join(entries) + bytes(payload))
    print(f"{output}: {len(frames)} frames, {output.stat().st_size} bytes")


def main() -> int:
    if len(sys.argv) < 3:
        print(f"usage: {Path(sys.argv[0]).name} output.ico frame.png...", file=sys.stderr)
        return 2
    try:
        pack(Path(sys.argv[1]), [Path(p) for p in sys.argv[2:]])
    except (OSError, ValueError) as err:
        print(f"{Path(sys.argv[0]).name}: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
