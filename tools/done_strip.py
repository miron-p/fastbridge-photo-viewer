"""Verify a multi-photo Develop session returns to the edited photo in Browse."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

from proof_smoke import chart


def run(binary):
    with tempfile.TemporaryDirectory(prefix="done-strip-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        folder.mkdir()
        originals = {}
        for i in range(24):
            path = folder / f"{i:02}.png"
            originals[path] = chart(path, 240 + i, 160)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_RAW_TEST="done-strip", GRAINSTRIDE_SMALL_TEST="1")
        result = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                                capture_output=True, timeout=100, text=True, errors="replace")
        events = [line for line in result.stdout.splitlines() if line.startswith("DONE_")]
        if (result.returncode or len(events) < 3 or events[0] != "DONE_STRIP,24,2,adjusted"
                or not events[1].startswith("DONE_GRID,") or not events[2].startswith("DONE_BATCH,")):
            raise RuntimeError(f"{result.returncode} {result.stdout[-900:]} {result.stderr[-900:]}")
        if any(hashlib.sha256(p.read_bytes()).digest() != h for p, h in originals.items()):
            raise RuntimeError("Source chart changed")
        print(*events[:3], sep="\n")
        print("Both edits, selection, batch undo, retained preview, grid scroll and 24 original hashes verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve(strict=True))
