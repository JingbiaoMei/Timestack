"""Stacking photos into one picture, by Timestack's engine: the program in desktop/engine, started here the way
ffmpeg is for videos. It reads one JSON request and answers in lines of JSON.

    find_photos()  -> the photos in folders and among files, in name order
    find_sets()    -> which of them are exposures of the same view, for HDR
    stack()        -> one picture from many photos
"""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from dataclasses import dataclass, field
from pathlib import Path

from .engine import VERSION, Cancelled, natural_key

JPEG_EXTS = {".jpg", ".jpeg"}
# Raw files built like a TIFF. HDR and Nightscape develop these. Other kinds use the JPEG inside.
RAW_EXTS = {".arw", ".sr2", ".nef", ".nrw", ".cr2", ".dng", ".pef", ".srw", ".3fr", ".erf", ".iiq"}


@dataclass(frozen=True)
class Kind:
    title: str
    text: str
    file: str                       # in the result's name
    can_line_up: bool = False       # the others show how things move past a camera that stands still


KINDS = {
    "hdr": Kind("HDR", "Different exposures of the same view in one picture, so that both a bright sky and dark "
                "ground show well. Photos shot with exposure bracketing are sorted into their sets.", "hdr", True),
    "mean": Kind("Average", "The average of all the photos: less noise, silky water and smooth clouds. People passing "
                 "by blur into faint ghosts.", "average", True),
    "median": Kind("Without passers-by", "Keeps what most of the photos show, so people, cars and anything else "
                   "passing through disappear. Up to 256 photos; 10 or more work best.", "clean", True),
    "lighten": Kind("Trails", "Keeps the brightest value of each pixel, so whatever moves and shines draws a trail: "
                    "stars, car lights, planes. For photos from a tripod.", "trails"),
    "comet": Kind("Comet trails", "Trails that fade behind whatever made them, like comets. For photos from a tripod.",
                  "comet"),
    "nightscape": Kind("Nightscape", "Keep both stars and ground sharp. Choose 10 to 30 raw files or JPEGs from "
                       "a tripod, all at the same exposure.", "nightscape"),
    "darken": Kind("Darkest", "Keeps the darkest value of each pixel: lights passing through disappear. For photos "
                   "from a tripod.", "darkest"),
}
MAX_MEDIAN = 256
FORMATS = {"jpeg": ".jpg", "tiff": ".tif", "dng": ".dng"}
# What result_path() names a stack. They are saved beside the photos, but are not photos to stack.
OURS = re.compile(rf"_({'|'.join(k.file for k in KINDS.values())})_\d+( \(\d+\))?$")


class EngineMissing(RuntimeError):
    pass


def engine_exe() -> str:
    """The engine: the one that came with the app, one built in this checkout, or one on the PATH."""
    name = "timestack-engine" + (".exe" if os.name == "nt" else "")
    here = Path(__file__).resolve().parent
    asked = os.environ.get("TIMESTACK_ENGINE")
    for p in ([Path(asked)] if asked else []) + [here / "bin" / name]:
        if p.is_file():
            return str(p)
    found = shutil.which(name)
    if found:
        return found
    raise EngineMissing("The stacking engine is missing. It comes with the downloads for Windows, macOS and Linux; "
                        "to build it in a copy of the source, install Rust and run:  python scripts/build_engine.py")


def _talk(request: dict, on_event=None, cancel: threading.Event | None = None) -> dict:
    """Sends the engine a request; returns its last event. `on_event` gets each event as it comes."""
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) if os.name == "nt" else 0
    proc = subprocess.Popen([engine_exe()], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            creationflags=flags)
    said: list[bytes] = []
    errors = threading.Thread(target=lambda: said.append(proc.stderr.read()), daemon=True)
    errors.start()
    done = threading.Event()

    def watch():
        while not done.wait(0.1):
            if cancel.is_set():
                proc.kill()
                return
    if cancel is not None:
        threading.Thread(target=watch, daemon=True).start()
    last: dict = {}
    try:
        try:
            proc.stdin.write(json.dumps(request).encode())
            proc.stdin.close()
        except OSError:
            pass                                    # it stopped already: its answer says why
        for line in proc.stdout:
            try:
                last = json.loads(line)
            except ValueError:
                continue
            if on_event and last.get("event") != "failed":
                on_event(last)
        proc.wait()
    finally:
        done.set()
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        proc.stdout.close()
        errors.join(5)
    if cancel is not None and cancel.is_set():
        raise Cancelled()
    if last.get("event") == "failed":
        raise RuntimeError(last.get("reason") or "The engine failed.")
    if proc.returncode or not last:
        words = b"".join(said).decode(errors="replace").strip()
        raise RuntimeError(f"The stacking engine stopped (code {proc.returncode}).\n{words[-1500:]}".strip())
    return last


def engine_version() -> str:
    return _talk({"do": "version"})["version"]


def find_photos(paths, *, prefer_raw=False, nightscape=False) -> list[Path]:
    """The JPEGs and raw files among `paths` and directly inside the folders among them, in name order. Of a photo
    saved both ways, the JPEG is taken, or the raw file if `prefer_raw`. Nightscape takes only raw files when there are
    any. Stacks made earlier are left out of a folder."""
    found: dict[Path, None] = {}
    for p in map(Path, paths):
        for f in (p.iterdir() if p.is_dir() else [p]):
            if f is not p and OURS.search(f.stem):
                continue
            if f.suffix.lower() in JPEG_EXTS | RAW_EXTS and not f.name.startswith(".") and f.is_file():
                found[f] = None
    if nightscape and any(f.suffix.lower() in RAW_EXTS for f in found):
        # A camera set to RAW + JPEG gives one of each for every exposure.
        return sorted((f for f in found if f.suffix.lower() in RAW_EXTS), key=lambda f: (natural_key(f.name), str(f)))
    preferred = RAW_EXTS if prefer_raw else JPEG_EXTS
    pairs = {(f.parent, f.stem) for f in found if f.suffix.lower() in preferred}
    photos = [f for f in found if f.suffix.lower() in preferred or (f.parent, f.stem) not in pairs]
    return sorted(photos, key=lambda f: (natural_key(f.name), str(f)))


def find_sets(photos: list[Path], cancel=None) -> list[list[Path]]:
    """The photos that are different exposures of the same view, set by set, in the order they were taken."""
    sets = _talk({"do": "sets", "files": [str(p) for p in photos]}, cancel=cancel)["sets"]
    return [[photos[i] for i in s] for s in sets]


def look(photo: Path, out: Path) -> int:
    """Writes a small JPEG of a photo; returns the way it is to be turned (as in EXIF, 1 to 8)."""
    return int(_talk({"do": "look", "file": str(photo), "out": str(out)})["orientation"])


def result_path(photos: list[Path], mode: str, fmt: str, folder=None) -> Path:
    """Where a stack goes: named after its first photo by name, beside the photos unless `folder` says otherwise. A
    number is added rather than overwriting an earlier one."""
    first = min(photos, key=lambda p: natural_key(p.name))
    stem = f"{first.stem}_{KINDS[mode].file}_{len(photos)}"
    base = Path(folder) if folder else first.parent
    out, n = base / (stem + FORMATS[fmt]), 1
    while out.exists():
        n += 1
        out = base / f"{stem} ({n}){FORMATS[fmt]}"
    return out


@dataclass
class Result:
    path: Path
    frames: int
    width: int
    height: int
    orientation: int = 1
    skipped: list = field(default_factory=list)     # (name, reason)
    blurred: list = field(default_factory=list)     # names: HDR photos blurred by camera shake
    seconds: float = 0.0
    warning: str | None = None
    layers: Path | None = None
    strokes: list = field(default_factory=list)
    check_border: bool = False

    def notes(self) -> list[str]:
        """What there is to say about it, in sentences."""
        out = [f"Left out {name}: {reason}." for name, reason in self.skipped]
        if self.warning:
            reason = {"few": "Too few photos. Try 10 to 30.",
                      "stars": "Too few stars are visible. Try a clearer sky.",
                      "clouds": "The stars did not line up. Clouds may have hidden them.",
                      "moved": "The camera moved. Use a steady tripod."}
            out.append(reason[self.warning] + " Only the ground was stacked.")
        elif self.check_border:
            out.append("Check the border between sky and ground.")
        if self.blurred:
            out.append(f"Blurred by camera shake, so they count for less: {', '.join(self.blurred)}.")
        return out


def stack(photos: list[Path], mode: str, out: Path, *, line_up: bool = True, comet_length: float = 30, quality: int = 95,
          preview: Path | None = None, on_event=None, cancel=None, fast=False, layers: Path | None = None) -> Result:
    """Makes one picture from `photos`: a 16-bit TIFF if `out` ends in .tif, a linear DNG (HDR from raw files only) if in
    .dng, else a JPEG. Fast HDR uses the JPEGs inside raw files. Raises Cancelled, or RuntimeError with the reason."""
    if len(photos) < 2:
        raise RuntimeError("A stack takes at least 2 photos.")
    if mode == "nightscape" and len(photos) > MAX_MEDIAN:
        raise RuntimeError(f"Nightscape takes up to {MAX_MEDIAN} photos. Choose fewer photos.")
    if mode == "median" and len(photos) > MAX_MEDIAN:
        raise RuntimeError(f"{KINDS[mode].title} takes up to {MAX_MEDIAN} photos; {len(photos)} were chosen.")
    out = Path(out)
    raw = mode == "hdr" and not fast and all(p.suffix.lower() in RAW_EXTS for p in photos)
    if out.suffix.lower() == ".dng" and not raw:
        raise RuntimeError("A linear DNG needs HDR from raw files.")
    out.parent.mkdir(parents=True, exist_ok=True)
    # Keep uncompressed frames beside the result, where there is room for photos.
    needs_room = mode in ("median", "nightscape") or raw
    work = tempfile.mkdtemp(prefix=".stacking-", dir=out.parent) if needs_room else None
    keep = False
    try:
        done = _talk({"do": "stack", "files": [str(p) for p in photos], "mode": mode, "line_up": line_up, "fast": fast,
                      "comet_length": comet_length, "out": str(out), "quality": quality, "work": work,
                      "preview": str(preview) if preview else None, "description": KINDS[mode].title,
                      "software": f"Timelapse Studio {VERSION}"}, on_event, cancel)
        if mode == "nightscape" and layers and not done.get("warning"):
            shutil.move(work, layers)
            keep = True
    finally:
        if work and not keep:
            shutil.rmtree(work, ignore_errors=True)
        out.with_suffix(".partial").unlink(missing_ok=True)
    return Result(Path(done["out"]), done["frames"], done["width"], done["height"], done["orientation"],
                  [(s["file"], s["reason"]) for s in done["skipped"]], done["blurred"], done["seconds"],
                  done.get("warning"), layers if keep else None, check_border=done.get("check_border", False))


def rejoin(result: Result, strokes: list, out: Path, preview: Path, cancel=None):
    """Render a corrected copy without reopening any of the photos."""
    if not result.layers:
        raise RuntimeError("The sky and ground are no longer available.")
    try:
        _talk({"do": "rejoin", "work": str(result.layers), "out": str(out), "preview": str(preview),
               "strokes": strokes}, cancel=cancel)
    finally:
        out.with_suffix(".partial").unlink(missing_ok=True)


def main(paths, mode: str, *, line_up=True, comet_length=30.0, fmt="jpeg", out_dir=None, fast=False) -> int:
    """tlstudio --stack: every folder is a stack of its own, and so are the files given one by one together. For HDR,
    each set of exposures is."""
    folders = [p for p in map(Path, paths) if p.is_dir()]
    files = [p for p in map(Path, paths) if not p.is_dir()]
    failures = 0
    for p in files:
        if not p.exists():
            print(f"Not found: {p}")
            failures += 1
    files = [p for p in files if p.exists()]
    for source in [[f] for f in folders] + ([files] if files else []):
        photos = find_photos(source, prefer_raw=mode == "hdr", nightscape=mode == "nightscape")
        print(f"\n=== {source[0] if len(source) == 1 else f'{len(source)} files'}: {len(photos)} photos")
        jobs = [photos]
        if mode == "hdr" and photos:
            jobs = find_sets(photos)
            if jobs:
                left = len(photos) - sum(map(len, jobs))
                print(f"  {len(jobs)} {'set' if len(jobs) == 1 else 'sets'} of exposures" + (f"; {left} photos are in none" if left else ""))
            elif len(photos) <= 9:
                jobs = [photos]                     # they do not say how they were exposed
            else:
                print("  No sets of different exposures found")
                failures += 1
        for job in jobs:
            try:
                if len(job) < 2:
                    raise RuntimeError("A stack takes at least 2 photos.")
                tty = sys.stdout is not None and sys.stdout.isatty()

                def show(e, tty=tty):
                    if tty and e["event"] in ("photo", "finishing"):
                        print(f"\r  {'Finishing' if e['event'] == 'finishing' else 'Photo'} {e['done']} of {e['total']}  ",
                              end="", flush=True)
                r = stack(job, mode, result_path(job, mode, fmt, out_dir), line_up=line_up, comet_length=comet_length,
                          on_event=show, fast=fast)
                print(("\r" if tty else "") + f"  Saved {r.path}  ({r.frames} photos, {r.seconds:.1f} s)")
                for note in r.notes():
                    print(f"    {note}")
            except KeyboardInterrupt:
                print("\nInterrupted.")
                return 130
            except EngineMissing:
                raise
            except (RuntimeError, OSError) as e:
                print(f"  FAILED: {e}")
                failures += 1
    return 1 if failures else 0
