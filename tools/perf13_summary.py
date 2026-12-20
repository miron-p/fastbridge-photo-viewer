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
    rounds = [int(r["round"]) for r in cells["baseline", "fresh"]]
    if not rounds or sorted(rounds) != list(range(1, len(rounds) + 1)):
        raise ValueError("Invalid trial order")
    rows = [r for cell in cells.values() for r in cell]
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    summarize(parser.parse_args().csv)
