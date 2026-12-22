"""Time synthetic Right Arrow input through GPU screenshot return in Browse."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from perf13 import ROOT, populate


def run(binary, folder, home, small, visits, cpu):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("GRAINSTRIDE_", "FASTBRIDGE_"))}
    env.update(GRAINSTRIDE_BENCH="1", FASTBRIDGE_FRAME_CHECK="1",
               GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home))
    if small:
        env["GRAINSTRIDE_SMALL_TEST"] = "1"
    command = [binary, "--cpu", folder] if cpu else [binary, folder]
    result = subprocess.run(command, cwd=home, env=env, timeout=120,
                            capture_output=True, text=True, encoding="utf-8", errors="replace")
    lines = result.stdout.splitlines()
    frames = [line.split(",")[1:] for line in lines if line.startswith("RENDERED,")]
    metrics = [line.split(",")[2:] for line in lines if line.startswith("METRIC,readback,")]
    if (result.returncode or len(frames) != visits or len(metrics) != visits
            or any(line.startswith("GPU verified") for line in lines) == cpu):
        raise RuntimeError(f"{result.returncode} {result.stdout[-850:]} {result.stderr[-900:]}")
    for index, (frame, metric) in enumerate(zip(frames, metrics), 1):
        i, requested, readback, error, change = frame
        if (int(i) != index or not 0 <= float(requested) <= float(readback) == float(metric[0])
                or not 0 <= float(error) <= 16 or not float(change) >= 10):
            raise ValueError(f"Unexpected rendered frame {frame}")
        yield [*frame, round(int(metric[1]) / 1e6, 2), round(int(metric[2]) / 1e6, 2)]


def main(args):
    builds = [("baseline", args.binary.resolve(strict=True))]
    if args.compare:
        builds.append(("candidate", args.compare.resolve(strict=True)))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "cache", "visit", "request_ms", "readback_ms",
                     "mean_channel_error", "previous_delta", "working_MB", "peak_MB"]
                    + (["build"] if args.compare else []))
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="rendered-") as temp:
        base = Path(temp).resolve()
        folder = base / "photos"
        folder.mkdir()
        populate(folder, args.visits + 1)
        originals = {p: hashlib.sha256(p.read_bytes()).digest() for p in sorted(folder.iterdir())[:5]}
        for n in range(1, args.rounds + 1):
            # Separate profiles prevent the first build from warming the second.
            for label, binary in builds[::1 if n % 2 else -1]:
                home = base / f"{n}-{label}"
                home.mkdir()
                for cache in ("fresh", "reopened"):
                    for row in run(binary, folder, home, args.small, args.visits, args.cpu):
                        writer.writerow([n, cache, *row] + ([label] if args.compare else []))
        if any(hashlib.sha256(p.read_bytes()).digest() != digest for p, digest in originals.items()):
            raise RuntimeError("Source fixture changed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--compare", type=Path,
                        help="Alternate with this candidate build using independent caches")
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--visits", default=32, type=int)
    parser.add_argument("--small", action="store_true")
    parser.add_argument("--cpu", action="store_true", help="Use the CPU preview path as a reference")
    args = parser.parse_args()
    if not 4 <= args.visits <= 128 or args.rounds < 1:
        parser.error("Use 4 to 128 visits and at least one round")
    main(args)
