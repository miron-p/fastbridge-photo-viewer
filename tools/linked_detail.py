"""Exercise linked zoom and independent edits in two native Develop windows."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def run(binary):
    sample = ROOT / "samples/Nikon D40X.NEF"
    original = hashlib.sha256(sample.read_bytes()).digest()
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="linked-detail-") as temp:
        home = Path(temp).resolve()
        folder = home / "photos"
        folder.mkdir()
        (home / "target").mkdir()
        raw = folder / sample.name
        shutil.copyfile(sample, raw)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_RAW_TEST="linked-detail", GRAINSTRIDE_SMALL_TEST="1")
        proc = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                              capture_output=True, timeout=120, text=True, errors="replace")
        lines = proc.stdout.splitlines()
        regions = [line for line in lines if line.startswith("LINKED_DETAIL,")]
        closed = any(line.startswith("METRIC,versions-closed,") for line in lines)
        if proc.returncode or len(regions) != 2 or not closed:
            raise RuntimeError(f"{proc.returncode} {proc.stdout[-700:]} {proc.stderr[-900:]}")
        if hashlib.sha256(raw.read_bytes()).digest() != original:
            raise RuntimeError("Develop modified the test RAW")
        print(*regions, sep="\n")
        print("Linked detail, independent Light and Dark edits, unchanged master and RAW verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve(strict=True))
