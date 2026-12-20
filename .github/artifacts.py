"""Publish only the expected binary packages for this native job."""
import hashlib
from pathlib import Path
import shutil
import sys
import tomllib
import zipfile

target = sys.argv[1]
arm = target.startswith("aarch64-")
version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
if target.endswith("windows-msvc"):
    arch = "arm64" if arm else "x64"
    stem = f"FastBridge-Photo-Viewer-{version}-{arch}"
    base = Path("target/installer")
    packages = [base / (stem + ext) for ext in (".msi", ".zip")]
    with zipfile.ZipFile(packages[1]) as archive:
        if archive.testzip() is not None:
            raise ValueError("Damaged portable ZIP")
        archive.getinfo(stem + "/portable.flag")
        for file in ("fastbridge.exe", "libraw.dll"):
            if archive.read(stem + "/" + file) != (Path("target/release") / file).read_bytes():
                raise ValueError(f"Unexpected {file} in portable ZIP")
else:
    arch = "arm64" if arm else "amd64"
    packages = [Path("target/deb") / f"fastbridge_{version.replace('-', '~')}_{arch}.deb"]

out = Path("target/verified")
out.mkdir()
with (out / "SHA256SUMS.txt").open("w", encoding="ascii", newline="\n") as manifest:
    for package in packages:
        if package.is_symlink() or not package.is_file() or not package.stat().st_size:
            raise ValueError(f"Expected {package}")
        dest = shutil.copyfile(package, out / package.name)
        digest = hashlib.sha256(dest.read_bytes()).hexdigest()
        print(digest, package.name)
        checksum = f"{digest}  {package.name}\n"
        manifest.write(checksum)
        if package.suffix == ".deb":
            (out / (package.name + ".sha256")).write_text(checksum, encoding="ascii", newline="\n")
