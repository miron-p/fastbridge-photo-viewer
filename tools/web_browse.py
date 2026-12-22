"""Compare cached browsing during same-process JPEG exports on public RAW copies."""
import argparse
import math
from pathlib import Path
import shutil
import statistics
import tempfile

from perf13 import ROOT, parse_trace, populate, trial, visit_rows
from web_batch import hashes, jpeg_digest


def sustained(binary, folder, visits, temp, cycles):
    rows = visit_rows(binary, folder, visits, temp, [], None, "scheduled", cycles)
    expected = None
    start = 0
    ends = [i for i, r in enumerate(rows) if r[0] == "READY"]
    if len(ends) != cycles + 1 or sum(r[:2] == ["METRIC", "web_batch"] for r in rows) != cycles:
        raise ValueError("Incomplete export or recovery sequence")
    print("Round,visit_median_ms,visit_p95_ms,final_visit_MB,batch_s,completion_MB,peak_so_far_MB,private_or_anon_MB,max_delivery_ms,max_frame_gap_ms,max_gpu_wait_so_far_ms")
    for i, end in enumerate(ends):
        group = rows[start:end]
        start = end + 1
        samples = [r for r in group if r[:2] == ["METRIC", "visit"]]
        if len(samples) != visits or int(rows[end][1]) != visits:
            raise ValueError("Missing cached visits")
        traces = list(parse_trace(group, samples))
        if any(step[9] == "render" for step in traces):
            raise ValueError("Unexpected render after priming")
        times = sorted(float(r[2]) for r in samples)
        summary = [statistics.median(times), times[math.ceil(0.95 * visits) - 1], int(samples[-1][3]) / 1e6]
        if i == cycles:
            idle = [r for r in group if r[:2] == ["METRIC", "web_idle"]]
            if len(idle) != 2 or not (7000 <= float(idle[0][2]) < 15000 <= float(idle[1][2])):
                raise ValueError("Missing idle recovery samples")
            for r in idle:
                print(f"Idle {float(r[2])/1000:.2f}s, working set {int(r[3])/1e6:.2f} MB, private/anon {int(r[5])/1e6:.2f} MB")
            print("Resume", *summary, sep=",")
            break
        batch, = [r for r in rows[start:ends[i+1]] if r[:2] == ["METRIC", "web_batch"]]
        out = Path(temp) / (f"web-output-{i}" if i else "web-output")
        actual = {f.name: jpeg_digest(f) for f in out.iterdir()}
        if len(actual) != 5 or (expected is not None and actual != expected):
            raise ValueError(f"Unexpected JPEGs or different output in batch {i+1}")
        expected = actual
        pressure, = [r for r in group if r[0] == "PRESSURE"]
        metrics = [*summary, float(batch[2])/1000, *(int(v)/1e6 for v in batch[3:6]),
                   max(float(t[1]) for t in traces), max(float(t[4]) for t in traces), float(pressure[4])]
        print(i + 1, *(round(x, 3) for x in metrics), sep=",")


def run(binary, rounds, visits, cycles):
    results = {"alone": [], "serial": [], "scheduled": []}
    expected = None
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
        home = Path(temp)
        folder = home / "browse"
        folder.mkdir()
        populate(folder)
        inputs = home / "web-input"
        inputs.mkdir()
        for name in ("Canon EOS 350D.CR2", "Nikon D40X.NEF", "Olympus E-P3.ORF",
                     "Pentax K-7.DNG", "Sony ILCE-7SM2.ARW"):
            shutil.copyfile(ROOT / "samples" / name, inputs / name)
        before = hashes(inputs.iterdir())
        trial(binary, folder, visits, temp)
        if cycles:
            sustained(binary, folder, visits, temp, cycles)
            if hashes(inputs.iterdir()) != before:
                raise ValueError("RAW input changed")
            return
        modes = list(results)
        for i in range(rounds):
            for mode in modes:
                metrics = []
                trace = []
                _, row = trial(binary, folder, visits, temp, trace=trace,
                               web_mode=None if mode == "alone" else mode, web_metrics=metrics)
                if any(step[9] == "render" for step in trace):
                    raise ValueError("Uncached visit after priming")
                if metrics:
                    out = home / "web-output"
                    actual = {f.name: jpeg_digest(f) for f in out.iterdir()}
                    if len(actual) != 5 or (expected is not None and actual != expected):
                        raise ValueError("Unexpected JPEGs or different output")
                    expected = actual
                    out.rename(home / f"{mode}-{i}")
                sample = [*row[3:6], *metrics]
                results[mode].append(sample)
                print(i + 1, mode, *sample, flush=True)
            modes = modes[1:] + modes[:1]
        if hashes(inputs.iterdir()) != before:
            raise ValueError("RAW input changed")
    print("Medians of visit p50/p95 ms, peak MB during visits, export seconds and overall peak MB")
    for mode, samples in results.items():
        print(mode, *(round(statistics.median(col), 3) for col in zip(*samples)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rounds", type=int, default=5, choices=range(1, 21))
    parser.add_argument("--visits", type=int, default=128, choices=range(16, 513), metavar="N")
    parser.add_argument("--cycles", type=int, choices=range(1, 51), metavar="N",
                        help="Run N scheduled batches in one process, then measure idle and resumed Browse")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.rounds, args.visits, args.cycles)
