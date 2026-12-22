"""Run native Develop, Workflow and Deliver on two disposable test charts."""
import argparse
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import zlib


def chunk(tag, payload):
    return (struct.pack(">I", len(payload)) + tag + payload
            + struct.pack(">I", zlib.crc32(tag + payload)))


def chart(path, width, height):
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            rows.extend((32 + 120 * x // width, 50 + 110 * y // height,
                         90 + 40 * ((x // 40 + y // 40) % 2)))
    data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    path.write_bytes(data)
    return hashlib.sha256(data).digest()


def run(binary, home):
    home.mkdir()
    folder = home / "photos"
    proof = home / "proof"
    for directory in (folder, proof, home / "target"):
        directory.mkdir()
    originals = {}
    for name, width, height in [("01-portrait.png", 320, 480), ("02-landscape.png", 640, 360)]:
        path = folder / name
        originals[path] = chart(path, width, height)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
    env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
               GRAINSTRIDE_RAW_TEST="copy-proof", GRAINSTRIDE_SMALL_TEST="1")
    log = home / "proof.log"
    with log.open("wb") as stream:
        result = subprocess.run([binary, "--smoke", folder], cwd=home, env=env,
                                stdout=stream, stderr=subprocess.STDOUT, timeout=100)
    output = log.read_text(encoding="utf-8", errors="replace")
    checks = ["PROOF_DEVELOP_COPY,crop,radial", "PROOF_WORKFLOW_CHECK,2",
              "PROOF_DELIVER_REVIEW,2,unpublished"]
    if result.returncode or [line for line in output.splitlines() if line in checks] != checks:
        raise RuntimeError(f"Native handoff failed ({result.returncode})\n{output[-1400:]}")
    if any(proof.iterdir()):
        raise RuntimeError("Review wrote to the public folder")
    if any(hashlib.sha256(p.read_bytes()).digest() != expected for p, expected in originals.items()):
        raise RuntimeError("Original changed")
    screenshot = home / "target/editor.png"
    print("Both originals unchanged, proof directory empty")
    print("Review screenshot", screenshot.resolve(strict=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("home", type=Path, help="New disposable directory under an existing parent")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.home.resolve())
