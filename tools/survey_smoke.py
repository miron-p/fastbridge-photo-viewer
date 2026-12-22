"""Exercise native Survey with 2,050 entries, two loupes and a damaged JPEG."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

from perf13 import ROOT, populate


def snapshot(folder):
    # Repeated entries are hard links to private copies of five public RAWs.
    hashes = {}
    files = {}
    for path in folder.iterdir():
        stat = path.stat()
        key = (stat.st_dev, stat.st_ino or path.name)
        if key not in hashes:
            hashes[key] = hashlib.sha256(path.read_bytes()).digest()
        files[path.name] = (key, hashes[key])
    return files


def run(binary, screenshot):
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
        home = Path(temp)
        folder = home / "photos"
        folder.mkdir()
        (home / "target").mkdir()
        populate(folder, 2049)
        (folder / "0012-damaged.jpg").write_bytes(b"damaged JPEG fixture")
        before = snapshot(folder)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=temp, GRAINSTRIDE_CACHE_HOME=temp,
                   GRAINSTRIDE_SMALL_TEST="1", GRAINSTRIDE_DESK_TEST="survey",
                   GRAINSTRIDE_SURVEY_FROM_GRID="1", GRAINSTRIDE_SURVEY_BOUNDARY="1")
        result = subprocess.run([binary, "--smoke", folder], env=env, cwd=home, timeout=130,
                                capture_output=True, text=True, errors="replace")
        rows = [line.split(",") for line in result.stdout.splitlines()
                if line.startswith("METRIC,survey-")]
        # A final repaint while the window closes can report the return twice.
        if (result.returncode or [r[1] for r in rows[:4]] != [
                "survey-entry", "survey-two-loupes", "survey-follow", "survey-back-in-browse"]
                or any(r[1] != "survey-back-in-browse" for r in rows[4:])):
            raise RuntimeError(f"{result.returncode} {result.stdout[-500:]} {result.stderr[-500:]}")
        if before != snapshot(folder):
            raise ValueError("Survey changed a source")
        data = (home / "target/survey.png").read_bytes()
        if screenshot:
            with screenshot.open("xb") as out:
                out.write(data)
        for row in rows[:4]:
            print(row[1], f"{int(row[3])/1e6:.2f} MB, peak {int(row[4])/1e6:.2f} MB")
        print(f"Verified {len(before)} source entries")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--screenshot", type=Path, help="Save a local screenshot to a new file")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.screenshot)
