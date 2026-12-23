"""Validate isolated runs and compare output completion intervals, without photo names."""
import argparse
import csv
from pathlib import Path
import sys


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_copies(sources, destination):
    for source in sources:
        require(source.read_bytes() == (destination / source.name).read_bytes(),
                "The imported file does not match its source")


def row(label, number, files):
    require(len(files) == 8, "Incomplete output")
    times = [p.stat().st_mtime_ns for p in files]
    for p in files:
        with p.open("rb") as f:
            require(f.read(2) == bytes.fromhex("ffd8"), "Missing JPEG header")
            f.seek(-2, 2)
            require(f.read() == bytes.fromhex("ffd9"), "Incomplete JPEG")
    return [label, number, round((max(times) - min(times)) / 1e9, 4),
            sum(p.stat().st_size for p in files)]


def normalized(p):
    data = bytearray(p.read_bytes())
    # Little CMS stamps the ICC creation date on first use in each process.
    start = data.index(b"ICC_PROFILE" + bytes([0, 1, 1])) + 14
    require(data[start+36:start+40] == b"acsp", "Invalid ICC header")
    data[start+24:start+36] = bytes(12)
    return data


def main(root):
    sources = sorted((root / "Card").glob("F0?.*"))
    stems = {f"F{i:02}" for i in range(1, 9)}
    require(len(sources) == 8 and {p.stem for p in sources} == stems, "Invalid source set")
    adobe = root / "Bridge"
    verify_copies(sources, adobe)
    jpg = sorted(adobe.glob("*.jpg"), key=lambda p: p.stat().st_mtime_ns)
    require(jpg and len(jpg) % 8 == 0, "Incomplete Bridge batch")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["path", "run", "first_to_last_s", "bytes"])
    for i in range(0, len(jpg), 8):
        batch = jpg[i:i+8]
        require({p.stem[:3] for p in batch} == stems, "Repeated or missing Bridge output")
        for p in batch:
            with p.open("rb") as f:
                data = f.read(65536)
            for tag in (b'Exposure2012="+0.50"', b'WhiteBalance="Auto"', b'64, 56',
                        b'192, 200', b'SplitToningShadowSaturation="12"',
                        b'SplitToningShadowHue="220"'):
                require(tag in data, "Missing Bridge recipe field " + repr(tag))
        writer.writerow(row("Bridge", i // 8 + 1, batch))
    runs = sorted(root.glob("FB-*/Fused"), key=lambda d: d.stat().st_mtime_ns)
    require(runs, "Missing FastBridge output")
    for number, folder in enumerate(runs, 1):
        verify_copies(sources, folder.parent / "Import")
        files = sorted(folder.glob("*.jpg"))
        require({p.stem[:3] for p in files} == stems, "Missing FastBridge output")
        for p in files:
            require(normalized(p) == normalized(runs[0] / p.name), "Rendering changed")
        writer.writerow(row("FastBridge", number, files))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    main(parser.parse_args().root)
