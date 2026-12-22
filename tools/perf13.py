"""Paired desktop RAW browsing trials. Run in an interactive desktop, outside the build."""
import argparse
import csv
import hashlib
import math
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIELDS = ("round", "build", "cache", "sha256", "files", "visits", "scan_ms",
          "ready_p50_ms", "ready_p95_ms", "visit_p50_ms", "visit_p95_ms",
          "peak_MB", "max_private_or_anon_MB", "ram", "disk", "rendered",
          "trim_visits", "throttle_visits", "gpu_waits", "max_gpu_wait_ms",
          "prefetch_promotions", "redisplays", "start_MB", "median_MB", "end_MB", "pairing")


def populate(folder, count=2048):
    """Five verified public RAW captures, cycled over distinct paths."""
    with (ROOT / "samples.csv").open(encoding="utf-8-sig", newline="") as src:
        fixtures = list(csv.DictReader(src))
    if len(fixtures) != 5:
        raise ValueError("Expected five public RAW fixtures")
    for index in range(count):
        row = fixtures[index % 5]
        if Path(row["File"]).name != row["File"] or row["License"] != "CC0-1.0":
            raise ValueError("Invalid fixture manifest")
        suffix = Path(row["File"]).suffix
        target = folder / f"{index:04}{suffix}"
        if index < 5:
            data = (ROOT / "samples" / row["File"]).read_bytes()
            if hashlib.sha256(data).hexdigest() != row["SHA256"]:
                raise ValueError("Incorrect sample checksum")
            target.write_bytes(data)
        else:
            target.hardlink_to(folder / f"{index % 5:04}{suffix}")


TRACE_FIELDS = ("round", "build", "cache", "visit", "ready_ms", "frame1_ms",
                "visit_ms", "max_update_gap_ms", "update_gaps_ms", "updates",
                "pressure", "throttled", "source", "queued_bytes", "skipped_writes",
                "working_set_MB")


def parse_trace(rows, visits):
    records = [r for r in rows if r[0] == "VISIT_TRACE"]
    if len(records) != len(visits):
        raise ValueError("Missing visit trace. Check the FastBridge build.")
    for i, (row, metric) in enumerate(zip(records, visits), 1):
        if len(row) != 13 or int(row[1]) != i:
            raise ValueError("Unexpected visit trace order or length")
        if row[10] not in ("disk", "ram", "render") or min(map(int, row[11:])) < 0:
            raise ValueError(f"Invalid cache trace at {i}")
        ready, first, total, gap, gaps = map(float, row[2:7])
        if not (0 <= ready <= first <= total == float(metric[2])
                and 0 <= gap <= gaps <= total):
            raise ValueError(f"Inconsistent visit timing at {i}")
        yield (*row[1:], round(int(metric[3]) / 1e6, 3))


def visit_rows(binary, folder, count, home, trace, backend, web_mode, cycles=None):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
    env.pop("FASTBRIDGE_BENCH_WEB", None)
    env.pop("FASTBRIDGE_WEB_CYCLES", None)
    if cycles:
        env["FASTBRIDGE_WEB_CYCLES"] = str(cycles)
    env.pop("FASTBRIDGE_FRAME_CHECK", None)
    if web_mode:
        env["FASTBRIDGE_BENCH_WEB"] = web_mode
    if backend:
        env["WGPU_BACKEND"] = backend
    env.pop("FASTBRIDGE_VISIT_TRACE", None)
    if trace is not None:
        env["FASTBRIDGE_VISIT_TRACE"] = "1"
    env.update(GRAINSTRIDE_BENCH="1", GRAINSTRIDE_VISITS=str(count),
               GRAINSTRIDE_CACHE_HOME=home, GRAINSTRIDE_DATA_HOME=home)
    result = subprocess.run([binary, folder], cwd=home, env=env, timeout=1800,
                            capture_output=True, text=True, encoding="utf-8", errors="replace")
    if result.returncode:
        raise RuntimeError(f"Viewer exited with {result.returncode}\n{result.stdout[-300:]}\n{result.stderr[-700:]}")
    rows = [line.split(",") for line in result.stdout.splitlines()]
    if backend and not any(line.lower().endswith(backend) for line in result.stdout.splitlines()):
        raise RuntimeError(f"Viewer did not select {backend}")
    return rows


def trial(binary, folder, count, home, expected=2048, trace=None, backend=None,
          web_mode=None, web_metrics=None):
    rows = visit_rows(binary, folder, count, home, trace, backend, web_mode)
    if web_mode:
        batch, = [r for r in rows if r[:2] == ["METRIC", "web_batch"]]
        web_metrics.extend([float(batch[2]) / 1000, int(batch[4]) / 1e6])
    signature = next(r for r in rows if r[0] == "FILES")
    ready = next(r for r in rows if r[0] == "READY")
    scan = next(r[2] for r in rows if r[:2] == ["METRIC", "scan"])
    if int(signature[1]) < count:
        raise ValueError(f"Only {signature[1]} images available for {count} visits")
    cache = next(r[2:] for r in rows if r[:2] == ["CACHE", str(count)])
    pressure = next((r[1:] for r in rows if r[0] == "PRESSURE"), [""] * 5)
    redisplays = next((r[1] for r in rows if r[0] == "REDISPLAYS"), "")
    if len(pressure) != 5:
        raise ValueError("Unexpected pressure diagnostics")
    visits = [r for r in rows if r[:2] == ["METRIC", "visit"]]
    if len(visits) != count or int(ready[1]) != count or (expected is not None and int(signature[1]) != expected):
        raise ValueError(f"Incomplete run. {len(visits)} visits, {ready[1]} deliveries")
    if trace is not None:
        trace.extend(parse_trace(rows, visits))
    times = sorted(float(r[2]) for r in visits)
    peak, private = (round(max(int(r[i]) for r in visits) / 1e6, 2) for i in [4, 5])
    start = next((round(int(r[3]) / 1e6, 2) for r in rows if r[:2] == ["METRIC", "empty"]), "")
    rss = [int(r[3]) / 1e6 for r in visits]
    if not peak:
        raise ValueError("Missing memory metrics")
    return signature, (scan, ready[3], ready[4], round(statistics.median(times), 4),
                       times[math.ceil(0.95 * count) - 1], peak, private, *cache, *pressure, redisplays,
                       start, round(statistics.median(rss), 2), round(rss[-1], 2))


def snapshot(folder):
    # Compare ordinary files before and after each run without reading photo
    # bytes into the OS cache. Names and timestamps never enter the report.
    result = {}
    with os.scandir(folder) as entries:
        for entry in entries:
            if entry.is_file(follow_symlinks=False):
                info = entry.stat(follow_symlinks=False)
                result[entry.name] = (info.st_size, info.st_mtime_ns)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", nargs="?", type=Path)
    parser.add_argument("--trace", type=Path,
                        help="Write per-visit timings without file names to a new CSV")
    parser.add_argument("--compare-backends", action="store_true",
                        help="Alternate DX12 and Vulkan with the same executable on Windows")
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--visits", default=256, type=int)
    parser.add_argument("--folder", type=Path,
                        help="Browse an existing folder in place with isolated profiles. Report no filenames.")
    parser.add_argument("--pairing", choices=("on", "off", "default"), default="default",
                        help="Set identical RAW + JPEG pairing preferences for both builds.")
    args = parser.parse_args()
    if args.rounds < 1 or not 1 <= args.visits <= 2048:
        parser.error("Use positive rounds and 1 to 2048 visits")
    if args.trace and (args.trace.exists() or not args.trace.parent.is_dir()):
        parser.error("Choose a new trace filename in an existing directory")
    if sys.platform == "win32" and args.candidate and (
            args.baseline.name.casefold() != args.candidate.name.casefold()):
        print("Warning: Windows process memory can vary with the executable name. "
              "Use fastbridge.exe in separate directories for a release comparison.",
              file=sys.stderr)
    trace_rows = []
    builds = []
    for label, binary in (("baseline", args.baseline), ("candidate", args.candidate)):
        if binary:
            builds.append((label, binary.resolve(strict=True),
                           hashlib.sha256(binary.read_bytes()).hexdigest()))
    if args.compare_backends:
        if args.candidate or sys.platform != "win32":
            parser.error("Use a single Windows executable with --compare-backends")
        builds = [(backend, *builds[0][1:]) for backend in ("dx12", "vulkan")]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(FIELDS)
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="perf13-") as root:
        if args.folder:
            photos = args.folder.resolve(strict=True)
            before = snapshot(photos)
            if len(before) < args.visits:
                parser.error("Choose a larger folder or fewer visits")
        else:
            photos = Path(root) / "fixtures"
            photos.mkdir()
            populate(photos)
        signature = None
        for seq in range(args.rounds):
            for label, binary, digest in builds[::(-1 if seq % 2 else 1)]:
                with tempfile.TemporaryDirectory(dir=root) as home:
                    if args.pairing != "default":
                        profile = Path(home) / "Grainstride"
                        profile.mkdir()
                        db = sqlite3.connect(profile / "catalog.sqlite3")
                        try:
                            with db:
                                db.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)")
                                db.execute("INSERT INTO browser04 VALUES ('prefs',?)",
                                           ('{"pairs":true}' if args.pairing == "on" else '{"pairs":false}',))
                        finally:
                            db.close()
                    for state in ("fresh", "reopened"):
                        trace = [] if args.trace else None
                        current, row = trial(binary, photos, args.visits, home,
                                             None if args.folder else 2048, trace,
                                             label if args.compare_backends else None)
                        if trace:
                            trace_rows.extend((seq + 1, label, state, *v) for v in trace)
                        if args.folder and snapshot(photos) != before:
                            raise ValueError("Source folder changed during trial")
                        if signature and current != signature:
                            raise ValueError("Folder order or content changed")
                        signature = current
                        writer.writerow([seq + 1, label, state, digest, current[1],
                                         args.visits, *row, args.pairing])
                        sys.stdout.flush()
    if args.trace:
        with args.trace.open("x", encoding="utf-8", newline="") as out:
            writer = csv.writer(out)
            writer.writerow(TRACE_FIELDS)
            writer.writerows(trace_rows)


if __name__ == "__main__":
    main()
