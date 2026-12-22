"""Verify independent paired previews on a real detached FastBridge viewport."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
# Synthetic solid black JPEG, 64 x 24. Its aspect ratio differs from the NEF.
JPEG = base64.b64decode(
    "/9j/4AAQSkZJRgABAQEAYABgAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsK"
    "CwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQU"
    "FBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCAAYAEADASIA"
    "AhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQA"
    "AAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3"
    "ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWm"
    "p6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEA"
    "AwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSEx"
    "BhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElK"
    "U1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3"
    "uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD8qqKK"
    "KACiiigAooooAKKKKACiiigAooooAKKKKACiiigD/9k="
)


def seed(home):
    photos = home / "photos"
    photos.mkdir()
    for stem in ("a", "b", "c"):
        shutil.copyfile(ROOT / "samples/Nikon D40X.NEF", photos / (stem + ".NEF"))
        (photos / (stem + ".JPG")).write_bytes(JPEG if stem != "c" else b"corrupt")
    for stem in ("d", "e"):
        (photos / (stem + ".JPG")).write_bytes(JPEG)
    db_path = home / "Grainstride/catalog.sqlite3"
    db_path.parent.mkdir()
    raw = photos / "b.NEF"
    stat = raw.stat()
    recipe = dict(version=8, stamp=[stat.st_size, stat.st_mtime_ns],
                  recipe=dict(exposure=0.75), history=[])
    layout = dict(mode="Filmstrip", edge=104, reverse=False, names=True, badges=True)
    views = dict(saved=[["Proofs", layout]], initial=layout, named="Proofs")
    db = sqlite3.connect(db_path)
    with db:
        db.execute("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        db.execute("INSERT INTO recipes VALUES(?,?)", (os.fsencode(raw), json.dumps(recipe)))
        db.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)")
        db.execute("INSERT INTO browser04 VALUES(?,?)", ("content2-views-v1", json.dumps(views)))
    db.close()
    return photos


def hashes(photos):
    return {p.name: hashlib.sha256(p.read_bytes()).digest() for p in photos.iterdir()}


def run(binary):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="paired-pane-") as temp:
        home = Path(temp).resolve()
        folder = seed(home)
        original = hashes(folder)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_DATA_HOME=str(home), GRAINSTRIDE_CACHE_HOME=str(home),
                   GRAINSTRIDE_DESK_TEST="second-pairs", GRAINSTRIDE_SMALL_TEST="1")
        proc = subprocess.run([binary, "--smoke", folder], env=env, cwd=home,
                              capture_output=True, timeout=120, text=True)
        if proc.returncode or "BROWSE2_OK jpeg raw jpeg adjusted fallback reuse=20" not in proc.stdout:
            raise RuntimeError(f"{proc.returncode} {proc.stdout[-700:]} {proc.stderr[-700:]}")
        if hashes(folder) != original:
            raise RuntimeError("The source folder changed during the pair check")
        print(next(line for line in proc.stdout.splitlines() if line.startswith("METRIC,second-pairs")))
        print("Independent RAW expansion, collapse, saved edit, damaged JPEG fallback, 20 preview transitions, hashes OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve(strict=True))
