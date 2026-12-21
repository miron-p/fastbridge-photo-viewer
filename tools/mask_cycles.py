"""Exercise editor open, change, optional undo and discard on a disposable v9 catalog."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import statistics
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def fixture(folder, home, grouped):
    photos = sorted((ROOT / "target").glob("reference-*.png"))
    if len(photos) != 5:
        raise ValueError("Run the ignored camera_families release test first")
    folder.mkdir()
    catalog = home / "Grainstride" / "catalog.sqlite3"
    catalog.parent.mkdir(parents=True)
    db = sqlite3.connect(catalog)
    db.execute("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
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


def run(binary, grouped, count, undo):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="mask-check-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        originals = fixture(folder, home, grouped)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_BENCH="1", GRAINSTRIDE_EDITOR_CYCLES=str(count),
                   GRAINSTRIDE_EDITOR_UNDO=str(int(undo)),
                   GRAINSTRIDE_CACHE_HOME=str(home), GRAINSTRIDE_DATA_HOME=str(home))
        result = subprocess.run([binary, folder], cwd=home, env=env, text=True,
                                capture_output=True, timeout=600, check=True)
        rows = [line.split(",") for line in result.stdout.splitlines()]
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
            if not any(b'"groups":' in f.read_bytes()[:65536] for f in proxies):
                raise RuntimeError("Could not verify the grouped preview cache")
        print("Grouped" if grouped else "Control", len(cycles), "cycles with undo" if undo else "cycles",
              "median ms", round(statistics.median(cycles), 2))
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
    args = parser.parse_args()
    if not 10 <= args.cycles <= 500:
        parser.error("Choose between 10 and 500 cycles")
    for grouped in (False, True):
        run(args.binary.resolve(strict=True), grouped, args.cycles, args.undo)
