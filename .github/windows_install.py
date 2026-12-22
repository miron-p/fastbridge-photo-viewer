"""Exercise the actual MSI only on disposable Windows GitHub runners."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import winreg
import zipfile

from package_checks import baseline, probe

NAME = "FastBridge Photo Viewer"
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
    portable = package.with_suffix(".zip")
    releases = ("1.1.0", "1.9.0") if arch == "x64" else ("1.2.0",)
    for previous in (None, *releases):
        mode = f"upgrade-{previous}" if previous else "clean"
        if previous:
            old = baseline(f"FastBridge-Photo-Viewer-{previous}-{arch}.msi")
            install(old, f"baseline-{previous}")
            if version() != previous or not (APP / "fastbridge.exe").is_file():
                raise ValueError("Missing baseline installation")
        install(package, mode)
        if version() != current:
            raise ValueError("Missing current registration")
        verify_payload(portable)
        probe(APP / "fastbridge.exe")
        install(package, mode + "-uninstall", remove=True)
        if version() is not None or (APP.exists() and any(p.is_file() for p in APP.rglob("*"))):
            raise ValueError("Uninstall left application files or registration behind")

    # Run after removal to catch accidental dependencies on the installed copy.
    with tempfile.TemporaryDirectory() as temp:
        with zipfile.ZipFile(portable) as archive:
            archive.extractall(temp)
        probe(Path(temp) / portable.stem / "fastbridge.exe")


if __name__ == "__main__":
    main(sys.argv[1])
