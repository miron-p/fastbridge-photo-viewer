"""Run isolated fresh and reopened folder trials. No photo paths in the report."""
import argparse
import hashlib
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--visits", type=int, default=1024)
    args = parser.parse_args()
    exe = args.binary.resolve(strict=True)
    folder = args.folder.resolve(strict=True)
    if not folder.is_dir() or not 1 <= args.visits <= 100000:
        parser.error("Provide a folder and 1 to 100000 visits")
    print("binary_sha256", hashlib.sha256(exe.read_bytes()).hexdigest())
    print("pass,files,visits,failed,ready_median_ms,visit_median_ms,visit_p95_ms,peak_MB")
    inventory = None
    with tempfile.TemporaryDirectory(prefix="fastbridge-bench-") as home:
        env = {k:v for k,v in os.environ.items() if not k.startswith("GRAINSTRIDE_")}
        env.update(GRAINSTRIDE_BENCH="1", GRAINSTRIDE_VISITS=str(args.visits),
                   GRAINSTRIDE_DATA_HOME=home, GRAINSTRIDE_CACHE_HOME=home)
        for label in ("fresh", "reopened"):
            run = subprocess.run([exe, folder], cwd=home, env=env, capture_output=True,
                                 text=True, errors="replace", timeout=1800)
            if run.returncode:
                raise SystemExit(f"Viewer exited with {run.returncode}")
            lines = [line.split(",") for line in run.stdout.splitlines()]
            signature = next((r for r in lines if r[0]=="FILES"), None)
            if not signature or (inventory and inventory != signature):
                raise SystemExit("Missing or changed folder inventory")
            inventory = signature
            visits = [r for r in lines if r[:2] in (["METRIC","visit"],["METRIC","failed"])]
            times = sorted(float(r[2]) for r in visits if r[1]=="visit")
            if not times or len(visits)!=min(int(signature[1]), args.visits):
                raise SystemExit("Incomplete trial")
            ready = next((r[3] for r in lines if r[0]=="READY"), "")
            peak = max(int(r[4]) for r in visits)
            print(label,signature[1],len(visits),len(visits)-len(times),ready,
                  round(statistics.median(times),3),times[math.ceil(.95*len(times))-1],
                  round(peak/1e6,1),sep=",",flush=True)

if __name__ == "__main__":
    main()
