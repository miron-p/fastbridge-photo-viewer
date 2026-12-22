"""Download the pinned public RAW samples into a fresh CI checkout."""
import csv
from hashlib import sha256
from pathlib import Path
import subprocess
from urllib.parse import quote

directory = Path("samples")
directory.mkdir(exist_ok=True)
with Path("samples.csv").open(newline="", encoding="utf-8-sig") as source:
    rows = list(csv.DictReader(source))
if len(rows) != 5:
    raise ValueError("Expected five samples")
for row in rows:
    name, url = row["File"], row["URL"]
    if (Path(name).name != name or row["License"] != "CC0-1.0"
            or not url.startswith("https://raw.pixls.us/getfile.php/")):
        raise ValueError("Invalid sample")
    photo = directory / name
    if not photo.exists():
        subprocess.run(["curl", "--fail", "--location", "--proto", "=https",
                        "--connect-timeout", "20", "--retry", "3", "--max-time", "180",
                        "--output", str(photo),
                        quote(url, safe=":/")], check=True)
    if sha256(photo.read_bytes()).hexdigest() != row["SHA256"]:
        raise ValueError(f"Checksum mismatch: {name}")
    print(f"Verified {name}")
