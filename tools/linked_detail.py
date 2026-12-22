"""Exercise linked zoom and independent edits in two native Develop windows."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def run(binary, recover, stress):
    sample = ROOT / "samples/Nikon D40X.NEF"
    original = hashlib.sha256(sample.read_bytes()).digest()
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="linked-detail-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        folder.mkdir()
        (home / "target").mkdir()
        raw = folder / sample.name
        shutil.copyfile(sample, raw)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_RAW_TEST="recover-detail" if recover else "linked-detail",
                   GRAINSTRIDE_SMALL_TEST="1")
        if stress:
            env["GRAINSTRIDE_DUAL_GPU"] = str(stress)
        proc = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                              capture_output=True, timeout=120, text=True, errors="replace")
        lines = proc.stdout.splitlines()
        regions = [line for line in lines if line.startswith("LINKED_DETAIL,")]
        closed = any(line.startswith("METRIC,versions-closed,") for line in lines)
        if stress:
            samples = [line.split(",") for line in lines if line.startswith("METRIC,dual-gpu,")]
            times = sorted(float(row[2]) for row in samples)
            previews = [line for line in lines if line.startswith("Editor preview gpu=true ")]
            print(f"{len(samples)} paired edits, {len(previews)} GPU previews")
            if times:
                peak = max(int(row[4]) for row in samples) / 1e6
                print(f"Median {statistics.median(times):.2f} ms, p95 {times[int(.95*len(times))]:.2f} ms, "
                      f"max {times[-1]:.2f} ms, process peak {peak:.1f} MB")
            if samples:
                print("Working set MB at first edit and every 32 edits",
                      [round(int(row[3]) / 1e6, 1) for i, row in enumerate(samples, 1)
                       if i == 1 or i % 32 == 0])
            if len(samples) != stress or len(previews) < 2 * stress:
                raise RuntimeError(f"Incomplete GPU stress run {proc.stdout[-700:]} {proc.stderr[-900:]}")
        if proc.returncode or len(regions) != 2 or not closed:
            raise RuntimeError(f"{proc.returncode} {proc.stdout[-700:]} {proc.stderr[-900:]}")
        if recover:
            steps = [line for line in lines if line.startswith("RECOVERY,")]
            if steps != ["RECOVERY,requested", "RECOVERY,fullscreen",
                         "RECOVERY,restored", "RECOVERY,visible",
                         "RECOVERY,minimized", "RECOVERY,restored", "RECOVERY,visible",
                         "RECOVERY,layout,10", "RECOVERY,layout,13"]:
                raise RuntimeError(f"Unexpected full-screen recovery events {steps}")
            print(*steps, sep="\n")
        if hashlib.sha256(raw.read_bytes()).digest() != original:
            raise RuntimeError("Develop modified the test RAW")
        print(*regions, sep="\n")
        print("Linked detail, independent Light and Dark edits, unchanged master and RAW verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--recover", action="store_true",
                        help="Exercise Bring windows here and layout recall with a full-screen and minimized editor")
    parser.add_argument("--stress", nargs="?", const=32, type=int, metavar="PAIRS",
                        help="Measure concurrent GPU exposure updates (default 32 pairs)")
    args = parser.parse_args()
    if args.stress is not None and not 1 <= args.stress <= 256:
        parser.error("--stress accepts 1 through 256 pairs")
    run(args.binary.resolve(strict=True), args.recover, args.stress)
