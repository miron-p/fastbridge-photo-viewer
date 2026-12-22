"""Summarize FastBridge browsing trials emitted by perf13.py."""
import argparse
from collections import defaultdict
import csv
from pathlib import Path
import statistics
import io


def summarize(path):
    data = path.read_bytes()
    text = data.decode("utf-16" if data.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig")
    cells = defaultdict(list)
    for row in csv.DictReader(io.StringIO(text)):
        cells[row["build"], row["cache"]].append(row)
    if not cells:
        raise ValueError("No trials found")
    reference = "dx12" if ("dx12", "fresh") in cells else "baseline"
    if reference == "dx12" and {key[0] for key in cells} != {"dx12", "vulkan"}:
        raise ValueError("Both graphics backends are required")
    rounds = [int(r["round"]) for r in cells[reference, "fresh"]]
    if not rounds or sorted(rounds) != list(range(1, len(rounds) + 1)):
        raise ValueError("Invalid trial order")
    rows = [r for cell in cells.values() for r in cell]
    if reference == "dx12" and len({r["sha256"] for r in rows}) != 1:
        raise ValueError("Backend comparison requires one executable")
    if len({(r["files"], r["visits"]) for r in rows}) != 1:
        raise ValueError("Mismatched corpus sizes")
    print(f'{len(rounds)} rounds, {rows[0]["files"]} files, {rows[0]["visits"]} visits per pass')
    print("build cache | scan | ready p50 / p95 | visit p50 / p95 | peak MB | private or anon MB | disk / rendered")
    builds = sorted({key[0] for key in cells})
    for build in builds:
        if len({r["sha256"] for r in rows if r["build"] == build}) != 1:
            raise ValueError("Executable changed between trials")
        for state in ("fresh", "reopened"):
            trials = cells[build, state]
            if [int(r["round"]) for r in trials] != rounds:
                raise ValueError("Incomplete trial")
            fields = ["scan_ms", "ready_p50_ms", "ready_p95_ms", "visit_p50_ms",
                      "visit_p95_ms", "peak_MB", "max_private_or_anon_MB", "disk", "rendered"]
            values = [(max if f in ("peak_MB", "max_private_or_anon_MB") else statistics.median)
                      (float(row[f]) for row in trials) for f in fields]
            print(build, state, "{:.2f} | {:.2f} / {:.2f} | {:.2f} / {:.2f} | {:.2f} | {:.2f} | {:.0f} / {:.0f}".format(*values))


def summarize_trace(path):
    """Report source and queue pressure separately for every measured pass."""
    groups = defaultdict(list)
    with path.open(encoding="utf-8-sig", newline="") as src:
        for row in csv.DictReader(src):
            groups[row["round"], row["build"], row["cache"]].append(row)
    if not groups:
        raise ValueError("No trace rows found")
    print("round build cache | visits | RAM/disk/render | >50ms RAM/disk/render"
          " | max gap ms | queue high MB | skipped writes")
    for group, rows in groups.items():
        if [int(r["visit"]) for r in rows] != list(range(1, len(rows) + 1)):
            raise ValueError("Missing or repeated visit in trace")
        def sources(data):
            return "/".join(str(sum(r["source"] == key for r in data))
                            for key in ("ram", "disk", "render"))
        slow = [r for r in rows if float(r["visit_ms"]) > 50]
        gap = max(float(r["max_update_gap_ms"]) for r in rows)
        high = max(int(r["queued_bytes"]) for r in rows) / 1e6
        skipped = max(int(r["skipped_writes"]) for r in rows)
        print(*group, f"| {len(rows)} | {sources(rows)} | {sources(slow)}"
              f" | {gap:.2f} | {high:.2f} | {skipped}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    parser.add_argument("--trace", type=Path, help="Additional visit detail from perf13.py --trace")
    args = parser.parse_args()
    summarize(args.csv)
    if args.trace:
        summarize_trace(args.trace)
