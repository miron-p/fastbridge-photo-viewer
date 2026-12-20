"""Collect third-party notices for the binary distribution."""
import csv
import io
import os
from pathlib import Path
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parent

def source(rel):
    path = ROOT / rel
    if path.resolve(strict=True) != path or not path.is_file():
        raise ValueError(f"Expected regular project file: {rel}")
    return path.read_bytes()


def notices(inventory, platform):
    # Only root-level license texts plus the specific default font notices.
    cargo = Path(os.environ.get("CARGO_HOME", Path.home()/".cargo"))
    registries = sorted((cargo/"registry/src").glob("index.crates.io-*"))
    if platform == "linux":
        build = Path(os.environ.get("GRAINSTRIDE_LINUX_BUILD", Path.home()/"grainstride-build"))
        registries = sorted((build/"cargo/registry/src").glob("index.crates.io-*")) + registries
    label = "Ubuntu" if platform == "linux" else "Windows"
    lock = tomllib.loads(source("Cargo.lock").decode())
    packages = {(p["name"], p["version"]) for p in lock["package"]}
    # The inventory spans architectures and optional dependencies. A clean
    # native runner only has sources for crates actually used by this target.
    tree = subprocess.check_output(
        ["cargo", "tree", "--locked", "--offline", "--prefix", "none",
         "--edges", "normal,build", "--format", "{p}", "--color", "never"],
        cwd=ROOT, text=True, encoding="utf-8")
    required = {(parts[0], parts[1].removeprefix("v")) for line in tree.splitlines()
                if (parts := line.split()) and parts[0] != "fastbridge"}
    sections, names, declarations = {}, [], []
    for row in csv.DictReader(io.StringIO(inventory.decode("utf-8-sig"))):
        if platform not in row["Platform"].split("+"):
            continue
        name, version = row["Crate"], row["Version"]
        if (name, version) not in packages:
            raise ValueError(f"Refresh THIRD-PARTY.csv for {name} {version}")
        if (name, version) not in required:
            continue
        required.remove((name, version))
        key = f"{name}-{version}"
        root = next((r/key for r in registries if (r/key).is_dir()), None)
        if not root:
            raise ValueError(f"No cached Cargo package for {key}")
        names.append(f"{key}    {row['Declared license or file']}    {row['Source']}")
        files = sorted(p for p in root.iterdir() if p.is_file() and
                       p.name.lower().startswith(("licen", "copying", "unlicense", "notice", "copyright"))
                       and p.suffix.lower() in ("", ".txt", ".md", ".rst", ".apache", ".mit"))
        if name == "epaint_default_fonts":
            files.extend(root/"fonts"/f for f in (
                "emoji-icon-font-mit-license.txt", "Hack-Regular.txt", "OFL.txt", "UFL.txt"
            ))
        if not files:
            declarations.append(key)
        for path in files:
            if path.resolve(strict=True) != path:
                raise ValueError(f"Linked notice file: {path.name}")
            text = path.read_text(encoding="utf-8-sig")
            sections.setdefault(text, []).append(f"{key}/{path.relative_to(root).as_posix()}")
    if required:
        raise ValueError(f"Missing dependency notices in THIRD-PARTY.csv: {sorted(required)}")
    if not sections or not names:
        raise ValueError(f"No {label} dependency notices found")
    lines = [f"{label} dependency declarations and available local notices", *names, "",
             "No separate root notice text found for these crates. See declarations and source links.",
             *declarations, ""]
    for text, labels in sections.items():
        lines.extend(["=" * 72, *labels, "", text])
    return "\n".join(lines).encode()


