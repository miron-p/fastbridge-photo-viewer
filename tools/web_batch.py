"""Compare five sharpened JPEG exports in separate serial and scheduled processes."""
import argparse
import datetime
import hashlib
import os
from pathlib import Path
import statistics
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def hashes(files):
    return {f.name: hashlib.sha256(f.read_bytes()).digest() for f in files}


def jpeg_digest(file):
    data = file.read_bytes()
    # Each fresh process timestamps its sRGB profile once. Compare every
    # other byte, including the complete compressed image and colour tags.
    start = data.index(b"ICC_PROFILE\0\x01\x01") + 14
    if data[start-18:start-16] != b"\xff\xe2" or data[start+36:start+40] != b"acsp":
        raise ValueError("Unexpected JPEG ICC header")
    datetime.datetime(*struct.unpack_from(">6H", data, start + 24))
    return hashlib.sha256(data[:start+24] + data[start+36:]).digest()


def run(binary, rounds):
    inputs = [ROOT / "samples" / name for name in (
        "Canon EOS 350D.CR2", "Nikon D40X.NEF", "Olympus E-P3.ORF",
        "Pentax K-7.DNG", "Sony ILCE-7SM2.ARW")]
    original = hashes(inputs)
    stats = {"serial": [], "scheduled": []}
    expected = None
    for i in range(rounds):
        for mode in list(stats)[::1 if i % 2 == 0 else -1]:
            with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
                out = Path(temp) / "export"
                out.mkdir()
                env = {k: v for k, v in os.environ.items()
                       if not k.startswith(("FASTBRIDGE_", "GRAINSTRIDE_"))}
                env.update(GRAINSTRIDE_DATA_HOME=temp, GRAINSTRIDE_CACHE_HOME=temp,
                           FASTBRIDGE_WEB_BATCH=str(out))
                if mode == "serial":
                    env["FASTBRIDGE_SERIAL"] = "1"
                result = subprocess.run([binary, "sharpened_web_batch_reference", "--nocapture"],
                                        env=env, cwd=ROOT, timeout=360, check=True,
                                        text=True, stdout=subprocess.PIPE)
                rows = [line.split(",") for line in result.stdout.splitlines()
                        if line.startswith("METRIC,web_batch,")]
                if len(rows) != 1:
                    raise RuntimeError(result.stdout)
                actual = {file.name: jpeg_digest(file) for file in out.iterdir()}
                if len(actual) != 5 or any(not name.endswith(".jpg") for name in actual):
                    raise RuntimeError("Missing or unexpected output")
                if expected is not None and actual != expected:
                    raise RuntimeError("Output filenames or JPEG contents changed")
                expected = actual
                seconds, peak = float(rows[0][2]) / 1000, int(rows[0][4]) / 1e6
                stats[mode].append((seconds, peak))
                print(i + 1, mode, round(seconds, 3), "s", round(peak, 2), "MB peak")
    if hashes(inputs) != original:
        raise RuntimeError("Source files changed")
    for mode, values in stats.items():
        median = statistics.median(t for t, _ in values)
        print(mode, "median seconds", round(median, 3), "photos/s", round(5 / median, 3),
              "max peak MB", round(max(m for _, m in values), 2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test_binary", type=Path)
    parser.add_argument("--rounds", type=int, default=5, choices=range(1, 21))
    args = parser.parse_args()
    run(args.test_binary.resolve(strict=True), args.rounds)
