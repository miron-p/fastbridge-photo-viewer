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


def memory_rows(lines, visits, name="GPU"):
    rows = [line.split(",")[1:] for line in lines if line.startswith(f"FRAME_{name},")]
    if len(rows) != visits:
        raise RuntimeError(f"Missing {name} samples. Check the build features and backend.")
    previous_peak = 0
    for index, row in enumerate(rows, 1):
        visit, allocated, reserved, *segments = map(int, row)
        if len(segments) != (2 if name == "NATIVE" else 0) or any(v < 0 for v in segments):
            raise ValueError(f"Unexpected {name} segments {row}")
        if visit != index or allocated <= 0 or reserved < allocated:
            raise ValueError(f"Unexpected {name} sample {row}")
        if name == "HEAP":
            if reserved < previous_peak:
                raise ValueError(f"Rust peak decreased at visit {index}")
            previous_peak = reserved
        yield [round(value / 1e6, 2) for value in (allocated, reserved, *segments)]


def region_rows(lines, visits):
    rows = {}
    for line in lines:
        if not line.startswith("FRAME_REGIONS,"):
            continue
        _, index, total, *sizes = line.split(",")
        index, total = int(index), int(total)
        remaining = total
        previous = 0
        for item in sizes:
            size, count, age = map(int, item.split(":"))
            if size < 2**20 or size <= previous or count < 1 or not 0 <= age < index:
                raise ValueError(f"Invalid allocation group {item}")
            previous = size
            remaining -= size * count
        if index in rows or total <= 0 or remaining < 0:
            raise ValueError(f"Invalid private memory snapshot at {index}")
        rows[index] = [round(total / 1e6, 2), " ".join(sizes)]
    if list(rows) != [1, *range(16, visits + 1, 16)]:
        raise RuntimeError("Unexpected private memory snapshot sequence")
    return rows


def run(binary, folder, home, small, visits, cpu, memory=False, arrows=False, heap=False,
        native=False, regions=False):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("GRAINSTRIDE_", "FASTBRIDGE_"))}
    env.update(GRAINSTRIDE_BENCH="1", FASTBRIDGE_FRAME_CHECK="1",
               GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home))
    if memory:
        env["FASTBRIDGE_FRAME_MEMORY"] = "1"
    if native:
        env["FASTBRIDGE_NATIVE_MEMORY"] = "1"
    if regions:
        env["FASTBRIDGE_TRACE_REGIONS"] = "1"
    if arrows:
        env["FASTBRIDGE_ARROWS_ONLY"] = "1"
    if small:
        env["GRAINSTRIDE_SMALL_TEST"] = "1"
    command = [binary, "--cpu", folder] if cpu else [binary, folder]
    result = subprocess.run(command, cwd=home, env=env, timeout=max(120, visits // 3),
                            capture_output=True, text=True, encoding="utf-8", errors="replace")
    lines = result.stdout.splitlines()
    event, sample = ("ARROW,", "arrow") if arrows else ("RENDERED,", "readback")
    frames = [line.split(",")[1:] for line in lines if line.startswith(event)]
    metrics = [line.split(",")[2:] for line in lines if line.startswith(f"METRIC,{sample},")]
    if (result.returncode or len(frames) != visits or len(metrics) != visits
            or any(line.startswith("GPU verified") for line in lines) == cpu):
        raise RuntimeError(f"{result.returncode} {result.stdout[-850:]} {result.stderr[-900:]}")
    gpu = list(memory_rows(lines, visits)) if memory else []
    rust = list(memory_rows(lines, visits, "HEAP")) if heap else []
    windows = list(memory_rows(lines, visits, "NATIVE")) if native else []
    snapshots = region_rows(lines, visits) if regions else {}
    for index, (frame, metric) in enumerate(zip(frames, metrics), 1):
        i, requested, elapsed, *pixels = frame
        if (int(i) != index or not 0 <= float(requested) <= float(elapsed) == float(metric[0])
                or (arrows and pixels) or (not arrows and (len(pixels) != 2
                    or not 0 <= float(pixels[0]) <= 16 or not float(pixels[1]) >= 10))):
            raise ValueError(f"Unexpected {sample} frame {frame}")
        if arrows:
            frame.extend(["", ""])
        row = [*frame, round(int(metric[1]) / 1e6, 2), round(int(metric[2]) / 1e6, 2)]
        if memory:
            row.extend([round(int(metric[3]) / 1e6, 2), *gpu[index - 1]])
        if heap:
            row.extend(rust[index - 1])
        if native:
            row.extend(windows[index - 1])
        if regions:
            row.extend(snapshots.get(index, ["", ""]))
        yield row


def main(args):
    builds = [("baseline", args.binary.resolve(strict=True))]
    if args.compare:
        builds.append(("candidate", args.compare.resolve(strict=True)))
    if args.compare_capture:
        builds = [("readback", builds[0][1]), ("arrow", builds[0][1])]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "cache", "visit", "request_ms",
                     "sample_ms" if args.compare_capture else "readback_ms",
                     "mean_channel_error", "previous_delta", "working_MB", "peak_MB"]
                    + (["private_or_anon_MB", "gpu_allocated_MB", "gpu_reserved_MB"]
                       if args.memory else [])
                    + (["rust_live_MB", "rust_peak_MB"] if args.heap else [])
                    + (["default_heap_allocated_MB", "default_heap_committed_MB",
                        "dxgi_local_MB", "dxgi_nonlocal_MB"] if args.native else [])
                    + (["private_regions_MB", "bytes_count_oldest_visits"] if args.regions else [])
                    + (["build"] if args.compare else [])
                    + (["sample"] if args.compare_capture else []))
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="rendered-") as temp:
        base = Path(temp).resolve()
        folder = base / "photos"
        folder.mkdir()
        if args.restart_pair:
            seed = base / "seed"
            seed.mkdir()
            populate(seed, 5)
            pair = [next(seed.glob(pattern)) for pattern in ("*.ORF", "*.DNG")]
            for index in range(args.visits + 1):
                source = pair[index % 2]
                (folder / f"{index:04}{source.suffix}").hardlink_to(source)
        else:
            populate(folder, args.visits + 1)
        originals = {p: hashlib.sha256(p.read_bytes()).digest() for p in sorted(folder.iterdir())[:5]}
        for n in range(1, args.rounds + 1):
            # Separate profiles prevent the first build from warming the second.
            for label, binary in builds[::1 if n % 2 else -1]:
                home = base / f"{n}-{label}"
                home.mkdir()
                for cache in ("fresh", "reopened"):
                    for row in run(binary, folder, home, args.small, args.visits, args.cpu,
                                   args.memory, arrows=label == "arrow", heap=args.heap,
                                   native=args.native, regions=args.regions):
                        writer.writerow([n, cache, *row] + ([label] if args.compare or args.compare_capture else []))
        if any(hashlib.sha256(p.read_bytes()).digest() != digest for p, digest in originals.items()):
            raise RuntimeError("Source fixture changed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    compare = parser.add_mutually_exclusive_group()
    compare.add_argument("--compare-capture", action="store_true",
                         help="Alternate screenshot and next-input samples on the same arrow route")
    compare.add_argument("--compare", type=Path,
                        help="Alternate with this candidate build using independent caches")
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--visits", default=32, type=int)
    parser.add_argument("--small", action="store_true")
    parser.add_argument("--restart-pair", action="store_true",
                        help="Alternate the Olympus and Pentax fixtures with JPEG restart markers")
    parser.add_argument("--cpu", action="store_true", help="Use the CPU preview path as a reference")
    parser.add_argument("--memory", action="store_true",
                        help="Require per-frame GPU allocator data and report private or anonymous MB")
    parser.add_argument("--heap", action="store_true",
                        help="Require a bench-heap build and report live and peak Rust heap requests")
    parser.add_argument("--native", action="store_true",
                        help="Include Windows default heap and DXGI segments. Implies --heap --memory")
    parser.add_argument("--regions", action="store_true",
                        help="Sample Windows private regions at visit 1 and every 16 visits. Implies --native")
    args = parser.parse_args()
    if args.regions:
        args.native = True
    if args.native:
        if sys.platform != "win32":
            parser.error("--native requires Windows")
        args.heap = args.memory = True
    if args.cpu and args.memory:
        parser.error("--memory requires the GPU preview path")
    if not 4 <= args.visits <= 2048 or args.rounds < 1:
        parser.error("Use 4 to 2048 visits and at least one round")
    main(args)
