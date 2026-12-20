"""Regenerate the checked-in icons with Python and resvg-py."""
from pathlib import Path
import struct
import resvg_py

root = Path(__file__).parent
sizes = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
header = struct.pack("<HHH", 0, 1, len(sizes))
images = bytearray()
for size in sizes:
    png = resvg_py.svg_to_bytes(svg_path=str(root / 'fastbridge.svg'), width=size, height=size)
    offset = 6 + 16 * len(sizes) + len(images)
    header += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset)
    images.extend(png)
(root / 'fastbridge.ico').write_bytes(header + images)
(root / 'fastbridge.png').write_bytes(png)
