"""Compare cached browsing during same-process JPEG exports on public RAW copies."""
import argparse
from pathlib import Path
import shutil
import statistics
import tempfile

from perf13 import ROOT, populate, trial
from web_batch import hashes, jpeg_digest


def run(binary, rounds, visits):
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
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.rounds, args.visits)
