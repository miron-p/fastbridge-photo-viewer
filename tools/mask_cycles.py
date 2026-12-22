"""Exercise editor open, change, optional undo and discard on a disposable v9 catalog."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def fixture(folder, home, grouped, raw=False, prefer_vulkan=False):
    photos = sorted((ROOT / "target").glob("reference-*.png"))
    if raw:
        photos = [ROOT / "samples" / name for name in (
            "Canon EOS 350D.CR2", "Nikon D40X.NEF", "Olympus E-P3.ORF",
            "Pentax K-7.DNG", "Sony ILCE-7SM2.ARW")]
    if len(photos) != 5:
        raise ValueError("Run the ignored camera_families release test first")
    folder.mkdir()
    catalog = home / "Grainstride" / "catalog.sqlite3"
    catalog.parent.mkdir(parents=True)
    db = sqlite3.connect(catalog)
    db.execute("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
    if prefer_vulkan:
        db.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT)")
        db.execute("INSERT INTO browser04 VALUES ('prefs',?)", (json.dumps({"prefer_vulkan": True}),))
    originals = {}
    for image in photos:
        path = folder / image.name
        shutil.copyfile(image, path)
        originals[path] = hashlib.sha256(path.read_bytes()).digest()
        if grouped:
            layers = [[7, dict(locked=True, kind="Luminance", center=50, exposure=60)],
                      [8, dict(locked=True, kind="Color", operation=2, center=230)]]
            info = path.stat()
            record = dict(version=9, stamp=[info.st_size, info.st_mtime_ns],
                          group_revisions=1, recipe=dict(advanced=dict(
                              groups=dict(version=1, layers=layers))), history=[])
            db.execute("INSERT INTO recipes VALUES(?,?)", (os.fsencode(path), json.dumps(record)))
    db.commit()
    db.close()
    return originals


def module_report(rows, count):
    metrics = [row for row in rows if row[0] == "METRIC"]
    labels = ("deliver", "workflow", "returned")
    samples = {label: [row for row in metrics if row[1] == label] for label in labels}
    for label, series in samples.items():
        if len(series) != count:
            raise RuntimeError(f"Expected {count} {label} samples, got {len(series)}")
    for label, series in samples.items():
        times = sorted(float(row[2]) for row in series)
        p95 = times[math.ceil(0.95 * count) - 1]
        print(label, "ms, median / p95", round(statistics.median(times), 2), round(p95, 2))
    visits = [float(row[2]) for row in samples["deliver"]]
    print("Deliver ms, median first five / subsequent visits",
          round(statistics.median(visits[:5]), 2), round(statistics.median(visits[5:]), 2))
    if sys.platform not in ("win32", "linux"):
        print("Process memory unavailable on this platform")
        return
    print("Process peak working set MB", round(max(int(row[4]) for row in metrics) / 1e6, 2))
    private = "private commit" if sys.platform == "win32" else "anonymous RSS"
    for label, seconds in (("idle", 7), ("idle_late", 15)):
        idle, = [row for row in metrics if row[1] == label]
        elapsed = float(idle[2]) / 1000
        if elapsed < seconds:
            raise RuntimeError(f"Early {label} measurement at {elapsed} s")
        print(f"Browse after {elapsed:.2f} s, working set / {private} MB",
              round(int(idle[3]) / 1e6, 2), round(int(idle[5]) / 1e6, 2))
    for row in rows:
        if row[0] == "IDLE_GPU":
            print("Idle GPU allocated / reserved MB", round(int(row[1]) / 1e6, 2),
                  round(int(row[2]) / 1e6, 2), "sensor textures", row[3])
            if int(row[3]):
                raise RuntimeError("Unused sensor texture retained")
    for label, series in samples.items():
        for column, name in [(3, "working set"), (5, private)]:
            values = [int(row[column]) / 1e6 for row in series]
            print(label, name, "MB, median first / last ten, sampled max",
                  round(statistics.median(values[:10]), 2),
                  round(statistics.median(values[-10:]), 2), round(max(values), 2))


def recovery_report(elapsed, visits):
    """Report a sustained return to the soft Browse target without enforcing a cap."""
    sizes = [int(row[3]) for row in visits]
    if not sizes or len(sizes) != len(elapsed) or min(sizes) <= 0:
        raise RuntimeError("Missing working set samples")
    high = [size > 400_000_000 for size in sizes]
    last = max((i for i, above in enumerate(high) if above), default=-1)
    if last < 0:
        print("Active Browse within 400 MB throughout")
    elif last + 1 == len(sizes) or elapsed[-1] - elapsed[last + 1] < 1:
        print("Active Browse recovery to 400 MB unconfirmed in this sequence")
    else:
        print("Active Browse at or below 400 MB through end from",
              round(elapsed[last + 1], 2), "s")
    for above, label in ((True, "above"), (False, "at or below")):
        times = sorted(float(row[2]) for flag, row in zip(high, visits) if flag == above)
        if times:
            print("Preview", label, "400 MB, visits / median / p95 ms", len(times),
                  round(statistics.median(times), 2), times[math.ceil(0.95 * len(times)) - 1])


def follow_report(rows, photos):
    steps = [r for r in rows if r[0] == "FOLLOW"]
    visits = [r for r in rows if r[:2] == ["METRIC", "follow"]]
    if len(steps) != 160 or len(visits) != len(steps):
        raise RuntimeError("Incomplete post-edit navigation")
    start = int(steps[0][2])
    for i, step in enumerate(steps):
        if int(step[1]) != i + 1 or int(step[2]) != (start + i) % photos:
            raise RuntimeError("Unexpected post-edit selection order")
    elapsed = [float(r[3]) / 1000 for r in steps]
    if elapsed[-1] < 15 or any(b <= a for a, b in zip(elapsed, elapsed[1:])):
        raise RuntimeError("Invalid post-edit timing")
    print("Post-edit navigation seconds", round(elapsed[-1], 2))
    for label, lo, hi in (("all", 0, len(steps)), ("first 40", 0, 40), ("last 40", 120, 160)):
        times = sorted(float(r[2]) for r in visits[lo:hi])
        print(label, "preview median / p95 / max ms", round(statistics.median(times), 2),
              times[math.ceil(0.95 * len(times)) - 1], times[-1], "over 50 ms", sum(t > 50 for t in times))
        print(label, "pressure / throttle visits", *(sum(int(r[k]) for r in steps[lo:hi]) for k in (4, 5)))
    if sys.platform in ("win32", "linux"):
        for second in (0, 7, 15):
            i = next(i for i, t in enumerate(elapsed) if t >= second)
            print("Active Browse", round(elapsed[i], 2), "s, working set MB", round(int(visits[i][3]) / 1e6, 2))
        print("Active Browse sampled max MB", round(max(int(r[3]) for r in visits) / 1e6, 2))
        recovery_report(elapsed, visits)


def run(binary, grouped, count, undo, modules=False, raw=False, verify_gpu=False,
        prefer_vulkan=False, follow=False):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="mask-check-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        originals = fixture(folder, home, grouped, raw, prefer_vulkan)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_BENCH="1", GRAINSTRIDE_EDITOR_CYCLES=str(count),
                   GRAINSTRIDE_EDITOR_UNDO=str(int(undo)),
                   GRAINSTRIDE_CACHE_HOME=str(home), GRAINSTRIDE_DATA_HOME=str(home))
        if prefer_vulkan:
            env.pop("WGPU_BACKEND", None)
            env.pop("WGPU_POWER_PREF", None)
        if follow:
            env["GRAINSTRIDE_FOLLOW_BROWSE"] = "1"
        if modules:
            env["GRAINSTRIDE_EDITOR_MODULES"] = "1"
        if verify_gpu:
            env["GRAINSTRIDE_VERIFY_REUSE"] = "1"
        log = home / "cycles.log"
        with log.open("wb") as stream:
            result = subprocess.run([binary, folder], cwd=home, env=env, text=True,
                                    stdout=stream, stderr=subprocess.PIPE, timeout=1800 if raw else 600)
        if result.returncode:
            raise RuntimeError(f"FastBridge exited {result.returncode}\n{result.stderr[-1200:]}")
        rows = [line.split(",") for line in log.read_text(encoding="utf-8").splitlines() if line]
        if prefer_vulkan and not any(row[-1].endswith("Vulkan") for row in rows):
            raise RuntimeError("The Vulkan preference did not select Vulkan")
        settled = [int(r[3]) / 1e6 for r in rows if r[:2] == ["METRIC", "settled"]]
        gpu = [int(r[1]) / 1e6 for r in rows if r[0] == "ENDURANCE_GPU"]
        cycles = [float(r[2]) for r in rows if r[:2] == ["METRIC", "cycle"]]
        if len(cycles) != count or len(settled) < count or not any(
                r[0] == "ENDURANCE_DONE" and int(r[2]) == count for r in rows):
            raise RuntimeError("Incomplete editor cycles")
        if undo and [int(r[1]) for r in rows if r[:1] == ["ENDURANCE_UNDO"]] != list(range(1, count + 1)):
            raise RuntimeError("Missing or repeated undo verification")
        if any(hashlib.sha256(p.read_bytes()).digest() != h for p, h in originals.items()):
            raise RuntimeError("Fixture changed")
        if grouped:
            proxies = (home / "Grainstride").rglob("*.proxy")
            headers = (f.read_bytes()[:65536] for f in proxies)
            if not any(b'"groups":' in header and b'/delivery-' not in header for header in headers):
                raise RuntimeError("Could not verify the grouped preview cache")
        print("Grouped" if grouped else "Control", len(cycles), "cycles with undo" if undo else "cycles",
              "median ms", round(statistics.median(cycles), 2))
        if verify_gpu:
            errors = [int(row[3]) for row in rows if row[0] == "ENDURANCE_REUSE"]
            if len(errors) != 2 * count or max(errors) > 32:
                raise RuntimeError("Missing or inaccurate DX12 sensor checks")
            print("Extended GPU check max channel error / 65535", max(errors))
        if modules:
            if ["ENDURANCE_SOURCE_RELEASED"] not in rows:
                raise RuntimeError("No confirmation that the decoded photo was released")
            if follow:
                follow_report(rows, len(originals))
            module_report(rows, count)
        for label, series in [("working set", settled), ("GPU allocations", gpu)]:
            if series:
                print(label, "MB, median first / last ten, max",
                      *(round(x, 2) for x in (statistics.median(series[:10]),
                                              statistics.median(series[-10:]), max(series))))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cycles", type=int, default=50)
    parser.add_argument("--undo", action="store_true", help="Restore and verify every edit before closing")
    parser.add_argument("--modules", action="store_true",
                        help="Visit Deliver and Workflow each cycle and measure the return to Browse")
    parser.add_argument("--raw", action="store_true", help="Use the five public RAW samples instead of reduced PNGs")
    parser.add_argument("--verify-gpu", action="store_true",
                        help="Check DX12 texture reuse against CPU pixels on every edit. Exclude these runs from timings.")
    parser.add_argument("--prefer-vulkan", action="store_true",
                        help="Set the Windows Vulkan preference in a disposable profile and verify the backend")
    parser.add_argument("--follow-browse", action="store_true",
                        help="After the last module cycle visit 160 previews before measuring idle memory")
    args = parser.parse_args()
    if args.follow_browse and not args.modules:
        parser.error("--follow-browse requires --modules")
    if args.prefer_vulkan and (sys.platform != "win32" or args.verify_gpu):
        parser.error("--prefer-vulkan requires Windows and is incompatible with DX12 verification")
    if not 10 <= args.cycles <= 500:
        parser.error("Choose between 10 and 500 cycles")
    for grouped in (False, True):
        run(args.binary.resolve(strict=True), grouped, args.cycles, args.undo,
            args.modules, args.raw, args.verify_gpu, args.prefer_vulkan, args.follow_browse)
