"""Verify a native Develop brush stroke through framebuffer capture."""
import argparse
import csv
import hashlib
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PHOTOS = ("Olympus E-P3.ORF", "Canon EOS 350D.CR2", "Nikon D40X.NEF",
          "Pentax K-7.DNG", "Sony ILCE-7SM2.ARW")


def run(binary, photo, size, pressure=False, exposure=False, recovery=False):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="brush-") as directory:
        home = Path(directory)
        folder = home / "photos"
        folder.mkdir()
        copy = folder / photo
        shutil.copyfile(ROOT / "samples" / photo, copy)
        before = hashlib.sha256(copy.read_bytes()).digest()
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("GRAINSTRIDE_", "FASTBRIDGE_"))}
        env.update(GRAINSTRIDE_DATA_HOME=directory, GRAINSTRIDE_CACHE_HOME=directory,
                   GRAINSTRIDE_RAW_TEST="brush-trial")
        if recovery:
            env["FASTBRIDGE_BRUSH_RECOVERY"] = "1"
            exposure = True
        if exposure:
            env["FASTBRIDGE_BRUSH_EXPOSURE"] = "1"
        if pressure:
            env["FASTBRIDGE_BRUSH_PRESSURE"] = "1"
        if size != "normal":
            env["GRAINSTRIDE_SMALL_TEST"] = size
        result = subprocess.run([binary, "--smoke", folder], env=env, cwd=home, timeout=90,
                                capture_output=True, text=True, encoding="utf-8", errors="replace")
        if list(folder.iterdir()) != [copy] or hashlib.sha256(copy.read_bytes()).digest() != before:
            raise RuntimeError("Unexpected change to source folder")
        lines = result.stdout.splitlines()
        data = [s.split(",")[1:] for s in lines if s.startswith("BRUSH,")]
        if result.returncode or len(data) != 1:
            raise RuntimeError(f"{photo} {size} {result.returncode} {result.stdout[-300:]} {result.stderr[-600:]}")
        if recovery and "BRUSH_RECOVERED" not in lines:
            raise RuntimeError(f"Missing restored Browse preview for {photo}")
        n, median, p95, release, live, final = map(float, data[0])
        if not (n == 100 and 0 < median <= p95 and math.isfinite(p95)
                and 0 < release < math.inf and 90 <= live <= n and 90 <= final <= n):
            raise ValueError(data)
        renders = sum(line.startswith("Editor preview gpu=") for line in lines)
        if not renders:
            raise RuntimeError("Missing editor preview trace")
        updates = [int(s.split(",")[1]) for s in lines if s.startswith("BRUSH_UPDATES,")]
        # The close request can take another repaint to reach the OS.
        if len(set(updates)) != 1 or (updates[0] < 2 if exposure else updates[0] != 0):
            raise RuntimeError(f"{photo} exposure={exposure} unexpected live updates {updates}")
        return [photo, size, *data[0], renders, updates[0]]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--size", choices=("compact", "small", "normal"), default="normal")
    parser.add_argument("--pressure", action="store_true", help="Simulate varying stylus force")
    parser.add_argument("--exposure", action="store_true", help="Paint with a local exposure adjustment")
    parser.add_argument("--recovery", action="store_true",
                        help="Paint exposure, undo, redo, cancel a second stroke and verify Done")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["photo", "window", "moves", "median_ms", "p95_ms", "release_ms",
                     "live_hits", "released_hits", "photo_renders", "live_photo_updates"])
    for sample in PHOTOS:
        writer.writerow(run(args.binary.resolve(strict=True), sample, args.size, args.pressure, args.exposure, args.recovery))
        sys.stdout.flush()
