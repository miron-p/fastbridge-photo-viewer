"""Run packaged binaries away from the build tree against verified CC0 files."""
import csv
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

PREVIEW = "v1.2.0-preview.1"
BASELINES = {
    "FastBridge-Photo-Viewer-1.1.0-x64.msi":
        ("v1.1.0", "9e186f6607000e31edc15f1137d8a98749933d7c29b471f8ed15fb5722c16b6f"),
    "FastBridge-Photo-Viewer-1.9.0-x64.msi":
        ("v1.9.0", "e82572442f5b249f1b040f2fd85623a47b0f7e4c9ab39491533fe13d7e41d3a9"),
    "FastBridge-Photo-Viewer-1.2.0-arm64.msi":
        (PREVIEW, "007a31ee5ed6f81f20632633e22909ab3579d5f9f3904e430461fadaf7e3b0e0"),
    "fastbridge_1.2.0_amd64.deb":
        (PREVIEW, "083ee30e20d59a0adceac3ab11288d1a7898d1af2b8018fdbbb6f677dafe917e"),
    "fastbridge_1.2.0_arm64.deb":
        (PREVIEW, "75a88081d25137d367192693fcde96e95b6f4dc35fe956c3d4677a77a4d180ad"),
}


def baseline(name):
    if os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("FASTBRIDGE_RUNNER") != "github-hosted":
        raise RuntimeError("Requires a disposable GitHub runner")
    tag, expected = BASELINES[name]
    url = f"https://github.com/miron-p/fastbridge-photo-viewer/releases/download/{tag}/{name}"
    path = Path(os.environ["RUNNER_TEMP"]) / name
    subprocess.run(["curl.exe" if os.name == "nt" else "curl", "--fail", "--location",
                    "--proto", "=https", "--retry", "3", "--max-time", "120",
                    "--output", path, url], check=True)
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise ValueError(f"Unexpected package contents for {name}")
    return path


def probe(binary):
    binary = Path(binary).resolve(strict=True)
    with Path("samples.csv").open(newline="", encoding="utf-8-sig") as stream:
        samples = {row["File"]: row["SHA256"] for row in csv.DictReader(stream)
                   if row["License"] == "CC0-1.0"}
    if len(samples) != 5:
        raise ValueError("Expected five public RAWs")
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp) / "Public RAW photos"
        folder.mkdir()
        for name, digest in samples.items():
            if Path(name).name != name:
                raise ValueError(name)
            photo = folder / name
            shutil.copyfile(Path("samples") / name, photo)
            if hashlib.sha256(photo.read_bytes()).hexdigest() != digest:
                raise ValueError(name)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=temp, GRAINSTRIDE_CACHE_HOME=temp)
        if os.name == "nt":
            # No DLLs from Cargo, setup scripts or the runner's imaging utilities.
            env["PATH"] = str(Path(env["SYSTEMROOT"]) / "System32")
        result = subprocess.run([binary, "--probe", folder], env=env, cwd=temp, timeout=180,
                                check=True, stdout=subprocess.PIPE)
        lines = result.stdout.decode("utf-8", errors="replace").splitlines()
        for name, digest in samples.items():
            modes = [line[len(name):].split()[0] for line in lines if line.startswith(name + " ")]
            if modes != ["EMBEDDED", "RAW"]:
                raise ValueError(f"Unexpected preview and detail modes for {name}: {modes}")
            if hashlib.sha256((folder / name).read_bytes()).hexdigest() != digest:
                raise ValueError(f"Original changed: {name}")
        print(f"{binary.name} verified five embedded previews, RAW renders and source hashes")


if __name__ == "__main__":
    if sys.argv[1] == "baseline":
        baseline(sys.argv[2])
    elif sys.argv[1] == "probe":
        probe(sys.argv[2])
    else:
        raise SystemExit("Expected baseline or probe")
