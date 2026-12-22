"""Verify saved Browse settings across a native restart, using disposable fixtures."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def seed(home):
    photos = sorted((ROOT / "target").glob("reference-*.png"))
    if len(photos) != 5:
        raise ValueError("Run the camera_families release test first")
    folder = home / "photos"
    folder.mkdir()
    for i, photo in enumerate(photos):
        shutil.copyfile(photo, folder / ("proof-target.png" if i == 4 else f"frame-{i}.png"))
    criteria = dict(text="proof-target", rating=0, exact=False, label="", rejected=0,
                    keyword="", collection="", kind=0)
    view = dict(name="Proof details", base=1, options=json.dumps(dict(focus=True, film=True)),
                recall=dict(filter=criteria, zoom=2.0))
    books = [dict(custom=[], default=0, unpinned=[], hidden=False) for _ in range(4)]
    books[0].update(custom=[view], default=10)
    db_path = home / "Grainstride" / "catalog.sqlite3"
    db_path.parent.mkdir()
    db = sqlite3.connect(db_path)
    with db:
        db.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)")
        db.execute("INSERT INTO browser04 VALUES(?, ?)", ("module-views-v1",
                   json.dumps(dict(books=books, migrated=True, delivery_builtins=8))))
    db.close()
    return folder


def hashes(folder):
    return {p.name: hashlib.sha256(p.read_bytes()).digest() for p in folder.iterdir()}


def run(binary):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="views-") as temp:
        home = Path(temp).resolve()
        folder = seed(home)
        original = hashes(folder)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_DESK_TEST="view-recall")
        for attempt in range(2):
            if attempt:
                env["GRAINSTRIDE_SMALL_TEST"] = "1"
                shutil.copyfile(folder / "frame-0.png", folder / "added.png")
                original["added.png"] = original["frame-0.png"]
            proc = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                                  capture_output=True, timeout=120, text=True)
            if proc.returncode or "VIEW_RECALL_OK" not in proc.stdout:
                raise RuntimeError(f"{proc.returncode} {proc.stdout[-500:]} {proc.stderr[-500:]}")
            if hashes(folder) != original:
                raise RuntimeError("The source folder changed during the view check")
            print("Restart" if attempt else "First launch", len(original), "photos",
                  "one match, filmstrip, native preview at 200%, sources unchanged")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve(strict=True))
