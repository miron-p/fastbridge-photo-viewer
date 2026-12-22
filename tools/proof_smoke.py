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


def run(binary, home, publish=False, large=False):
    home.mkdir()
    folder = home / "photos"
    proof = home / "proof"
    for directory in (folder, proof, home / "target"):
        directory.mkdir()
    originals = {}
    scale = 2 if large else 1
    for name, width, height in [("01-portrait.png", 320, 480), ("02-landscape.png", 640, 360)]:
        path = folder / name
        originals[path] = chart(path, width * scale, height * scale)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
    env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
               GRAINSTRIDE_RAW_TEST="copy-proof", GRAINSTRIDE_SMALL_TEST="1")
    if publish:
        env["GRAINSTRIDE_PROOF_PUBLISH"] = "1"
    log = home / "proof.log"
    with log.open("wb") as stream:
        result = subprocess.run([binary, "--smoke", folder], cwd=home, env=env,
                                stdout=stream, stderr=subprocess.STDOUT, timeout=100)
    output = log.read_text(encoding="utf-8", errors="replace")
    checks = ["PROOF_DEVELOP_COPY,crop,radial", "PROOF_WORKFLOW_CHECK,2",
              "PROOF_DELIVER_REVIEW,2,unpublished"]
    if publish:
        checks.append("PROOF_LOCAL_PUBLISH,2,verified")
    if result.returncode or [line for line in output.splitlines() if line in checks] != checks:
        raise RuntimeError(f"Native handoff failed ({result.returncode})\n{output[-1400:]}")
    if publish:
        files = list(proof.iterdir())
        if len(files) != 5 or len(list(proof.glob("*.jpg"))) != 4 or not (proof / "index.html").is_file():
            raise RuntimeError(f"Unexpected local proof contents {files}")
        rows = [line for line in output.splitlines() if line.startswith("PROOF_PIXEL,")]
        if len(rows) != 4:
            raise RuntimeError(f"Expected two thumbnail and preview pairs, got {rows}")
        for i, line in enumerate(rows):
            print(line)
            _, item, width, height, _ = line.split(",")
            expected = (384, 480)[i // 2] * scale
            if i % 2 == 0:
                expected = min(expected, 560)
            if int(item) != i // 2 or max(int(width), int(height)) != expected:
                raise RuntimeError(f"Unexpected proof size or order {line}")
    elif any(proof.iterdir()):
        raise RuntimeError("Review wrote to the public folder")
    if any(hashlib.sha256(p.read_bytes()).digest() != expected for p, expected in originals.items()):
        raise RuntimeError("Original changed")
    screenshot = home / "target/editor.png"
    print("Both originals unchanged,", "local proof verified" if publish else "proof directory empty")
    print("Review screenshot", screenshot.resolve(strict=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("home", type=Path, help="New disposable directory under an existing parent")
    parser.add_argument("--publish", action="store_true",
                        help="After review, write and verify a local proof inside the disposable folder")
    parser.add_argument("--large", action="store_true",
                        help="Double both chart dimensions to exercise thumbnail downsampling")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.home.resolve(), args.publish, args.large)
