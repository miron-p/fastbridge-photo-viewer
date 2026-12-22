"""Verify a multi-photo Develop session returns to the edited photo in Browse."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

from proof_smoke import chart


def run(binary, large=False, detached=False):
    with tempfile.TemporaryDirectory(prefix="done-strip-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        folder.mkdir()
        originals = {}
        count = 802 if large else 24
        for i in range(count):
            path = folder / f"{i:03}.png"
            if i < 24:
                originals[path] = chart(path, 240 + i, 160)
            else:
                source = folder / f"{i % 24:03}.png"
                path.write_bytes(source.read_bytes())
                originals[path] = originals[source]
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.pop("FASTBRIDGE_BATCH_STRESS", None)
        env.pop("FASTBRIDGE_BATCH_DETACHED", None)
        if detached:
            env["FASTBRIDGE_BATCH_DETACHED"] = "1"
        if large:
            env["FASTBRIDGE_BATCH_STRESS"] = "1"
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_RAW_TEST="done-strip", GRAINSTRIDE_SMALL_TEST="1")
        result = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                                capture_output=True, timeout=100, text=True, errors="replace")
        events = [line for line in result.stdout.splitlines() if line.startswith("DONE_")]
        if (result.returncode or len(events) < 3 or events[0] != f"DONE_STRIP,{count},2,adjusted"
                or not events[1].startswith("DONE_GRID,") or not events[2].startswith("DONE_BATCH,")):
            raise RuntimeError(f"{result.returncode} {result.stdout[-900:]} {result.stderr[-900:]}")
        if any(hashlib.sha256(p.read_bytes()).digest() != h for p, h in originals.items()):
            raise RuntimeError("Source chart changed")
        metrics = [line for line in result.stdout.splitlines() if line.startswith("METRIC,batch-")]
        if [line.split(",")[1] for line in metrics] != ["batch-review", "batch-apply", "batch-inspect", "batch-undo"]:
            raise RuntimeError(f"Missing batch timings {metrics}")
        print(*metrics, sep="\n")
        if detached and events[3:] != ["DONE_CHILD,protected,unsaved"]:
            raise RuntimeError(f"Missing concurrent edit check {events}")
        print(*events, sep="\n")
        print(f"Both edits, selection, batch undo, retained preview, grid scroll and {count} original hashes verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--large", action="store_true", help="Apply settings to 800 disposable targets")
    parser.add_argument("--detached", action="store_true", help="Keep a separate Develop window editing throughout")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.large, args.detached)
