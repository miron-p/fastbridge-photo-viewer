"""Exercise the actual MSI only on disposable Windows GitHub runners."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tomllib
import urllib.request
import winreg
import zipfile

NAME = "FastBridge Photo Viewer"
PREVIOUS = "FastBridge-Photo-Viewer-1.9.0-x64.msi"
DIGEST = "e82572442f5b249f1b040f2fd85623a47b0f7e4c9ab39491533fe13d7e41d3a9"
APP = Path(os.environ["LOCALAPPDATA"]) / "Programs" / NAME
KEY = "Software\\" + NAME


def version():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as key:
            return winreg.QueryValueEx(key, "INSTALLDIR")[0]
    except FileNotFoundError:
        return None


def install(package, step, remove=False):
    log = Path(os.environ["RUNNER_TEMP"]) / (step + ".log")
    print(step, package.name, flush=True)
    result = subprocess.run(["msiexec.exe", "/x" if remove else "/i", package.resolve(),
                             "/qn", "/norestart", "/L*v", log], timeout=180)
    if result.returncode:
        # Never publish the full log containing runner properties.
        for line in log.read_bytes().replace(b"\0", b"").splitlines():
            if b"Return value 3" in line or b"Error " in line[:12]:
                print(line[:200])
        result.check_returncode()


def verify_payload(portable):
    with zipfile.ZipFile(portable) as archive:
        for entry in archive.namelist():
            folder, rel = entry.split("/", 1)
            if folder != portable.stem or ".." in Path(rel).parts or Path(rel).anchor:
                raise ValueError(entry)
            if rel in ("portable.flag", "PORTABLE.txt"):
                continue
            if (APP / rel).read_bytes() != archive.read(entry):
                raise ValueError(f"MSI payload differs from portable build for {rel}")
    if (APP / "portable.flag").exists():
        raise ValueError("Installed app would start in portable mode")


def main(arch):
    if (os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("FASTBRIDGE_RUNNER") != "github-hosted"
            or arch not in ("x64", "arm64") or APP.exists() or version() is not None):
        raise RuntimeError("Requires a clean GitHub-hosted Windows runner")
    current = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    package = Path("target/installer") / f"FastBridge-Photo-Viewer-{current}-{arch}.msi"
    # The public 1.9.0 release shipped only x64.
    if arch == "x64":
        old = Path(os.environ["RUNNER_TEMP"]) / PREVIOUS
        url = "https://github.com/miron-p/fastbridge-photo-viewer/releases/download/v1.9.0/"
        with urllib.request.urlopen(url + PREVIOUS, timeout=60) as response:
            data = response.read()
        if hashlib.sha256(data).hexdigest() != DIGEST:
            raise ValueError("Unexpected public MSI")
        old.write_bytes(data)
        install(old, "baseline")
        if version() != "1.9.0" or not (APP / "fastbridge.exe").is_file():
            raise ValueError("Missing baseline installation")
    install(package, "upgrade" if arch == "x64" else "clean")
    if version() != current:
        raise ValueError("Missing current registration")
    verify_payload(package.with_suffix(".zip"))
    install(package, "uninstall", remove=True)
    if version() is not None or (APP.exists() and any(p.is_file() for p in APP.rglob("*"))):
        raise ValueError("Uninstall left application files or registration behind")


if __name__ == "__main__":
    main(sys.argv[1])
