#!/usr/bin/env python3
"""Package sips-generated PNGs in an ICNS container (no image re-encoding)."""
import struct
import sys
from pathlib import Path

icons = {
    b"icp4": ("icon_16x16.png", 16),
    b"icp5": ("icon_32x32.png", 32),
    b"icp6": ("icon_32x32@2x.png", 64),
    b"ic07": ("icon_128x128.png", 128),
    b"ic08": ("icon_256x256.png", 256),
    b"ic09": ("icon_512x512.png", 512),
    b"ic10": ("icon_512x512@2x.png", 1024),
    b"ic11": ("icon_16x16@2x.png", 32),
    b"ic12": ("icon_32x32@2x.png", 64),
    b"ic13": ("icon_128x128@2x.png", 256),
    b"ic14": ("icon_256x256@2x.png", 512),
}
iconset, output = map(Path, sys.argv[1:])
chunks = []
for tag, (name, size) in icons.items():
    data = (iconset / name).read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack(">II", data[16:24]) != (size, size):
        raise ValueError(f"not a valid {size}x{size} PNG: {name}")
    chunks.append(tag + struct.pack(">I", 8 + len(data)) + data)
body = b"".join(chunks)
output.write_bytes(b"icns" + struct.pack(">I", 8 + len(body)) + body)
