#!/usr/bin/env python3
"""Time the Studio engine on local files. Build it first with desktop/scripts/build_engine.py.

    scripts/bench_nightscape.py --photos *.ARW --count 20 --out output/nightscape

Repeat the input list if necessary. The output folder keeps previews, the JPEG and an
edited TIFF. They can contain the photos' shooting details. Remove scratch layers on exit.
"""
import argparse
import json
import resource
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def cpu_time():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def measure(engine, request):
    cpu = cpu_time()
    started = time.monotonic()
    proc = subprocess.Popen([engine], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    with proc:
        proc.stdin.write(json.dumps(request))
        proc.stdin.close()
        result = {}
        for line in proc.stdout:
            event = json.loads(line)
            if event["event"] == "photo" and event["done"] == event["total"]:
                print(f"  Photos ready at {time.monotonic() - started:.2f} s", flush=True)
            elif event["event"] == "finishing" and event["done"] * 2 == event["total"]:
                print(f"  Ground ready at {time.monotonic() - started:.2f} s", flush=True)
            elif event["event"] == "saving":
                print(f"  Integration finished at {time.monotonic() - started:.2f} s", flush=True)
            elif event["event"] == "failed":
                raise SystemExit(event["reason"])
            elif event["event"] == "done":
                result = event
    if proc.returncode or not result:
        raise SystemExit(f"The engine stopped with code {proc.returncode}.")
    return result, time.monotonic() - started, cpu_time() - cpu


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--photos", type=Path, nargs="+", required=True)
    parser.add_argument("--count", type=int)
    parser.add_argument("--runs", type=int, default=2)
    parser.add_argument("--engine", type=Path, default=Path("desktop/timelapse_studio/bin/timestack-engine"))
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    count = args.count if args.count is not None else len(args.photos)
    if not 3 <= count <= 256 or args.runs < 1:
        parser.error("Choose 3 to 256 photos and at least one run.")
    files = [str(args.photos[i % len(args.photos)]) for i in range(count)]
    args.out.mkdir(parents=True, exist_ok=True)
    for i in range(args.runs):
        folder = Path(tempfile.mkdtemp(prefix="night-", dir=args.out))
        print(f"Run {i + 1}, {count} photos, results in {folder}", flush=True)
        with tempfile.TemporaryDirectory(dir=folder) as work:
            req = {"do": "stack", "mode": "nightscape", "work": work, "files": files,
                   "out": str(folder / "picture.jpg"), "preview": str(folder / "preview.jpg")}
            data, elapsed, cpu = measure(args.engine, req)
            if data.get("warning"):
                raise SystemExit(f"Only the ground was stacked ({data['warning']}).")
            print(f"  {data['width']} x {data['height']}, {data['aligned']} lined up, "
                  f"JPEG in {elapsed:.2f} s ({cpu:.2f} s CPU)", flush=True)
            stroke = {"sky": False, "radius": 0.01, "points": [[0.4, 0.5], [0.6, 0.5]]}
            req.update({"do": "rejoin", "out": str(folder / "edited.tif"), "strokes": [stroke]})
            _, edited, cpu = measure(args.engine, req)
            print(f"  Edited TIFF in {edited:.2f} s ({cpu:.2f} s CPU)", flush=True)
    peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    print(f"Peak across runs {peak * (1 if sys.platform == 'darwin' else 1024) / 1e6:.0f} MB")


if __name__ == "__main__":
    main()
