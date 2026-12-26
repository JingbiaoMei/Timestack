"""Built-in end-to-end check: `tlstudio --self-test`.

Generates a small flickering sequence, analyzes it, renders H.264 / H.265 / ProRes with the bundled
ffmpeg and reads the videos back. Also stacks three exposures into an HDR picture, and checks that 16-bit
TIFF / PNG frames decode at full precision and that the render sidecar (.tls.json) is written. Used by the release builds on every platform and handy in bug
reports (it prints the versions of everything involved).
"""
from __future__ import annotations

import json
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
from PIL import Image
from PIL.TiffImagePlugin import IFDRational


def make_sequence(folder, n: int = 48, size=(480, 270), seed: int = 0) -> Path:
    """Write a synthetic sunset: brightness trend + random flicker + one exposure jump."""
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(seed)
    w, h = size
    base = np.linspace(150, 95, n) + rng.normal(0, 4.0, n)
    base[n // 2] += 25
    ramp = np.linspace(-25, 25, w, dtype=np.float32)[None, :, None]
    tint = np.array([0, 4, 16], np.float32)
    for i in range(n):
        noise = rng.normal(0, 2.0, (h, w, 1)).astype(np.float32)
        img = np.clip(base[i] + ramp + noise + tint, 0, 255).astype(np.uint8)
        Image.fromarray(img, "RGB").save(folder / f"FRAME_{i + 1:04d}.jpg", quality=92)
    return folder


def _read_luma(ffmpeg: str, path: str, w: int, h: int) -> np.ndarray:
    raw = subprocess.run([ffmpeg, "-v", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "gray", "-"],
                         capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.uint8).reshape(-1, h, w).mean(axis=(1, 2))


def versions() -> dict:
    import PIL
    import scipy

    from . import __version__
    from . import engine as E
    v = {"timelapse-studio": __version__, "python": sys.version.split()[0],
         "platform": f"{platform.system()} {platform.release()} {platform.machine()}",
         "frozen": str(bool(getattr(sys, "frozen", False))), "numpy": np.__version__,
         "scipy": scipy.__version__, "pillow": PIL.__version__}
    try:
        import pyqtgraph
        import PySide6
        v["pyside6"] = PySide6.__version__
        v["pyqtgraph"] = pyqtgraph.__version__
    except Exception as e:   # batch use works without a GUI toolkit
        v["pyside6"] = f"unavailable ({e.__class__.__name__})"
    try:
        exe = E.ffmpeg_exe()
        out = subprocess.run([exe, "-version"], capture_output=True, text=True, timeout=30).stdout
        v["ffmpeg"] = (out.splitlines() or ["?"])[0].replace("ffmpeg version ", "")
    except Exception as e:
        v["ffmpeg"] = f"unavailable ({e})"
    try:
        from . import stacking
        v["stacking engine"] = stacking.engine_version()
    except Exception as e:
        v["stacking engine"] = f"unavailable ({str(e).splitlines()[0]})"
    return v


def make_bracket(folder, stops=(0, -2, 2), size=(640, 480), start=1) -> Path:
    """Photos of one view at different exposures, each a little moved, as if taken by hand."""
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(5)
    w, h = size
    edge = 24
    blocks = np.kron(rng.uniform(0.02, 0.9, ((h + 2 * edge) // 16 + 1, (w + 2 * edge) // 16 + 1, 3)), np.ones((16, 16, 1)))
    light = blocks[:h + 2 * edge, :w + 2 * edge]
    light[:, : (w + 2 * edge) // 2] *= 0.12                  # half in the shade
    for i, ev in enumerate(stops):
        dx, dy = (0, 0) if i == 0 else rng.integers(-9, 10, 2)
        view = light[edge + dy: edge + dy + h, edge + dx: edge + dx + w] * 2.0 ** ev
        exif = Image.Exif()
        exif.get_ifd(0x8769).update({0x829A: IFDRational(round(2.0 ** ev * 1000), 100000), 0x829D: IFDRational(8),
                                     0x8827: 100, 0x9003: f"2026:10:20 17:{start:02d}:{i:02d}"})
        img = Image.fromarray((np.clip(view, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8))
        img.save(folder / f"B{start + i:04d}.jpg", quality=95, subsampling=0, exif=exif)
    return folder


def run_self_test(keep: str | None = None, codecs=("h264", "h265", "prores")) -> int:
    from . import engine as E
    from . import image16

    results: list = []

    def check(name, ok, detail=""):
        results.append(ok)
        print(f"  [{'PASS' if ok else 'FAIL'}] {name}" + (f" - {detail}" if detail else ""), flush=True)

    print("Timelapse Studio self-test")
    for k, val in versions().items():
        print(f"  {k:17s} {val}")
    tmp = Path(keep) if keep else Path(tempfile.mkdtemp(prefix="tlstudio-selftest-"))
    t0 = time.time()
    try:
        seq = make_sequence(tmp / "seq")
        frames = E.scan_folder(seq)
        checks = E.run_checks(frames, "16:9")
        check("scan and checks", len(frames) == 48 and all(c.status == "pass" for c in checks),
              ", ".join(f"{c.name}={c.status}" for c in checks))
        an = E.analyze(seq, frames)
        try:
            check("analyze", len(an.frames) == 48 and not an.failed, f"{len(an.frames)} frames")
            fit = E.fit_target(an.means, E.CurveParams(), an.hist)
            # spread of the frame-to-frame steps: a steady sunset trend has none, flicker has a lot
            before, after = float(np.std(np.diff(fit.original))), float(np.std(np.diff(fit.result)))
            check("deflicker", after < 0.2 * before, f"frame-to-frame variation {before:.2f} -> {after:.3f}")
            ff = E.ffmpeg_exe()
            last = None
            for codec in codecs:
                out = E.OutputParams(path=str(tmp / f"out_{codec}{E.CODECS[codec][1]}"),
                                     width=320, height=180, codec=codec, crf=14)
                try:
                    res = E.render(an, fit, out)
                    luma = _read_luma(ff, res.path, 320, 180)
                    off = float(np.median(luma - fit.result))
                    dev = float(np.max(np.abs(luma - fit.result - off)))
                    check(f"render {codec}", len(luma) == 48 and dev < 1.5,
                          f"{len(luma)} frames, max deviation from prediction {dev:.2f} levels")
                    last = res
                except Exception as e:
                    check(f"render {codec}", False, str(e).splitlines()[0] if str(e) else repr(e))
            if last is not None:
                try:
                    meta = json.loads(Path(last.sidecar).read_text(encoding="utf-8"))
                    check("render sidecar", meta.get("schema_version") == E.SIDECAR_VERSION
                          and meta["source"]["frame_count"] == 48, Path(last.sidecar).name)
                except Exception as e:
                    check("render sidecar", False, f"{e.__class__.__name__}: {e}")
        finally:
            an.close()
        try:
            from . import stacking
            photos = stacking.find_photos([make_bracket(tmp / "bracket")])
            sets = stacking.find_sets(photos)
            r = stacking.stack(sets[0], "hdr", stacking.result_path(sets[0], "hdr", "jpeg"))
            with Image.open(r.path) as im:
                ok = im.size == (640, 480) and "HDR" in str(im.getexif().get(0x010E))
            check("stacking (HDR)", ok and r.frames == 3 and not r.skipped, f"{len(sets)} set, {r.frames} photos lined up")
        except Exception as e:
            missing = e.__class__.__name__ == "EngineMissing" and not getattr(sys, "frozen", False)
            check("stacking (HDR)", missing, "not checked: " + str(e).split(".")[0] if missing else str(e))
        # 16-bit frames: Pillow would keep only the high byte (0x1234 -> 18); these must stay exact
        deep = tmp / "deep"
        deep.mkdir()
        a = np.zeros((6, 8, 3), np.uint16)
        a[...] = (0x1234, 0xABCD, 0x00FF)
        image16.write_tiff16(deep / "a.tif", a)
        image16.write_png16(deep / "b.png", a)
        got = [(f.bits, E.decode_float(f)[0, 0] * 257.0) for f in E.scan_folder(deep)]
        check("16-bit input", len(got) == 2 and all(b == 16 and np.allclose(v, (0x1234, 0xABCD, 0x00FF), atol=0.01)
                                                    for b, v in got),
              ", ".join(f"{b}-bit {np.round(v).astype(int).tolist()}" for b, v in got))
    except Exception as e:
        check("self-test", False, f"{e.__class__.__name__}: {e}")
    finally:
        if not keep:
            shutil.rmtree(tmp, ignore_errors=True)
    ok = all(results)
    print(f"{'PASS' if ok else 'FAIL'} ({sum(results)}/{len(results)} checks, {time.time() - t0:.1f} s)")
    return 0 if ok else 1
