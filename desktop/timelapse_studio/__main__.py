"""
Timelapse Studio entry point.

    python -m timelapse_studio                       open the GUI
    python -m timelapse_studio "E:\\folder"          open the GUI on a folder
    python -m timelapse_studio --batch F1 F2 ...     process folders without the GUI
    python -m timelapse_studio --stack hdr F1 ...    stack the photos in folders into one picture each
    python -m timelapse_studio --self-test           check the installation end to end

Installed with pip, the same commands are `timelapse-studio` (GUI, no console window on Windows)
and `tlstudio` (console). The Windows / macOS / Linux downloads contain both executables.

In batch mode each folder uses the settings saved for it in the GUI (curve, anchors, output),
or the defaults if it was never opened. Command-line options override them.
"""
from __future__ import annotations

import argparse
import sys
import tempfile
import time
import traceback
from pathlib import Path

from ._version import __version__


def _bar(prefix: str):
    t0 = time.time()
    last = [0.0]

    def cb(i, n, msg):
        now = time.time()
        if 0 < i < n and now - last[0] < 0.5:      # throttle console updates
            return
        last[0] = now
        if n <= 0:
            print(f"\r{prefix}: {msg}".ljust(70), end="", flush=True)
            return
        el = time.time() - t0
        eta = el / i * (n - i) if i else 0
        print(f"\r{prefix}: {i}/{n} ({100 * i / n:3.0f}%)  ~{eta:4.0f}s left  ", end="", flush=True)
        if i >= n:
            print()
    return cb


def batch(args) -> int:
    from . import engine as E
    failures = 0
    for folder in args.folders:
        print(f"\n=== {folder}")
        if not Path(folder).is_dir():
            print("  Not a folder - skipped")
            failures += 1
            continue
        saved = None if args.ignore_saved else E.load_settings(folder)
        curve, out, extra = saved if saved else (E.CurveParams(), E.OutputParams(), {})
        order = args.order or extra.get("order") or "name"
        ratio = args.ratio or extra.get("ratio") or "16:9"
        frames = E.scan_folder(folder, order)
        checks = E.run_checks(frames, ratio)
        for c in checks:
            print(f"  [{c.status.upper():4}] {c.name}: {c.message}")
        if any(c.status == "fail" for c in checks) and not args.force:
            print("  Skipped because a check failed (use --force to render anyway)")
            failures += 1
            continue

        for attr, val in (("smooth_frames", args.smooth), ("monotonic", args.monotonic),
                          ("outliers", args.outliers), ("strength", args.strength), ("max_ev", args.max_ev),
                          ("direction", args.direction), ("method", args.method)):
            if val is not None:
                setattr(curve, attr, val)
        if args.size:
            out.width, out.height = (int(v) for v in args.size.lower().split("x"))
        for attr, val in (("fps", args.fps), ("codec", args.codec), ("crf", args.crf), ("preset", args.preset),
                          ("fit", args.fit), ("workers", args.workers)):
            if val is not None:
                setattr(out, attr, val)
        if args.save_frames:
            out.save_frames = True
        auto_name = Path(E.default_output_path(folder, out)).name
        if args.out_dir:
            out.path = str(Path(args.out_dir) / auto_name)
        elif not out.path or extra.get("out_auto", True) or args.fps or args.size or args.codec:
            out.path = E.default_output_path(folder, out)

        an = None
        try:
            an = E.analyze(folder, frames, _bar("  Measuring"), workers=out.workers)
            for name, err in an.failed:
                print(f"  WARNING: {name} could not be decoded and is left out of the video ({err})")
            fit = E.fit_target(an.means, curve, an.hist)
            print(f"  Flicker {fit.jumpiness(fit.original):.2f} -> {fit.jumpiness(fit.result):.3f}   "
                  f"correction {fit.ev.min():+.2f} .. {fit.ev.max():+.2f} EV   trend: {fit.direction}")
            res = E.render(an, fit, out, _bar("  Rendering"), curve=curve, order=order)
            print(f"  Saved {res.path}")
            for name, err in res.replaced:
                print(f"  WARNING: {name} could not be read and was replaced by the previous frame ({err})")
            if saved is None:
                E.save_settings(folder, curve, out, {"ratio": ratio, "order": order, "out_auto": True})
        except KeyboardInterrupt:
            print("\nInterrupted.")
            return 130
        except Exception as e:
            print(f"\n  FAILED: {e}")
            failures += 1
        finally:
            if an is not None:
                an.close()
    return 1 if failures else 0


def _fatal(text: str, gui: bool) -> None:
    """Make a startup failure visible even without a console (pythonw, windowed executables)."""
    where = "(no log)"
    try:
        import logging

        from .paths import setup_logging
        where = str(setup_logging(gui=gui))
        logging.getLogger("timelapse_studio").error("Fatal error:\n%s", text)
    except Exception:
        pass
    msg = f"Timelapse Studio stopped because of an error:\n\n{text[-1800:]}\nLog: {where}"
    if sys.stderr is not None and not gui:
        print(msg, file=sys.stderr)
        return
    try:
        from PySide6.QtWidgets import QApplication, QMessageBox
        _app = QApplication.instance() or QApplication(sys.argv)
        QMessageBox.critical(None, "Timelapse Studio", msg)
        return
    except Exception:
        pass
    if sys.platform == "win32":
        try:
            import ctypes
            ctypes.windll.user32.MessageBoxW(None, msg, "Timelapse Studio", 0x10)
            return
        except Exception:
            pass
    if sys.stderr is not None:
        print(msg, file=sys.stderr)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="tlstudio",
                                 description="Timelapse deflicker + video export. Opens the GUI unless --batch.")
    ap.add_argument("folders", nargs="*", help="image-sequence folder(s)")
    ap.add_argument("--version", action="version", version=f"Timelapse Studio {__version__}")
    ap.add_argument("--batch", action="store_true", help="process the folders without the GUI")
    ap.add_argument("--stack", choices=["hdr", "mean", "median", "lighten", "comet", "darken", "nightscape"], metavar="KIND",
                    help="stack the photos of each folder (or the files given) into one picture without the GUI: hdr, "
                         "mean (average), median (without passers-by), lighten (trails), comet, darken (darkest) or nightscape")
    ap.add_argument("--self-test", action="store_true",
                    help="render a small synthetic sequence with every codec and check the result")
    ap.add_argument("--keep", metavar="DIR", help=argparse.SUPPRESS)          # self-test: keep files in DIR
    ap.add_argument("--gui-smoke-test", action="store_true", help=argparse.SUPPRESS)
    ap.add_argument("--force", action="store_true", help="render even if a check fails")
    ap.add_argument("--ignore-saved", action="store_true", help="ignore settings saved in the GUI")
    ap.add_argument("--out-dir", help="put all videos or stacked pictures in this folder")
    g = ap.add_argument_group("stacking")
    g.add_argument("--no-line-up", action="store_true",
                   help="use the photos as they are; hdr, mean and median line up photos taken by hand")
    fmt = g.add_mutually_exclusive_group()
    fmt.add_argument("--dng", action="store_true", help="save a linear DNG for HDR from raw files")
    g.add_argument("--fast-hdr", action="store_true", help="use the JPEGs inside raw files for faster HDR")
    fmt.add_argument("--tiff", action="store_true", help="save a 16-bit TIFF instead of a JPEG")
    g.add_argument("--comet-length", type=float, default=30, help="photos a comet trail takes to fade (default 30)")
    g = ap.add_argument_group("curve")
    g.add_argument("--smooth", type=float, help="smoothness window in frames (default 120)")
    g.add_argument("--monotonic", type=float, help="0-100 (default 50)")
    g.add_argument("--outliers", type=float, help="0-100 (default 50)")
    g.add_argument("--strength", type=float, help="0-100 %% (default 100)")
    g.add_argument("--max-ev", type=float, help="max correction in stops (default 1.0)")
    g.add_argument("--direction", choices=["auto", "down", "up", "none"])
    g.add_argument("--method", choices=["gain", "gamma"])
    g = ap.add_argument_group("output")
    g.add_argument("--fps", type=float, help="default 30")
    g.add_argument("--size", help="WxH, default 3840x2160")
    g.add_argument("--codec", choices=["h264", "h265", "prores"])
    g.add_argument("--crf", type=int)
    g.add_argument("--preset", choices=["ultrafast", "veryfast", "fast", "medium", "slow"])
    g.add_argument("--fit", choices=["crop", "fit", "stretch"])
    g.add_argument("--save-frames", action="store_true", help="also write corrected JPEG frames")
    g.add_argument("--workers", type=int)
    g.add_argument("--ratio", help="aspect ratio to check, e.g. 16:9 or Any")
    g.add_argument("--order", choices=["name", "time"])
    args = ap.parse_args(argv)
    gui = not (args.batch or args.self_test or args.stack)
    try:
        if args.self_test:
            from .selftest import run_self_test
            return run_self_test(args.keep)
        if args.stack:
            if not args.folders:
                ap.error("--stack needs at least one folder, or the photos")
            if (args.dng or args.fast_hdr) and args.stack != "hdr":
                ap.error("--dng and --fast-hdr are for HDR only")
            if args.dng and args.fast_hdr:
                ap.error("A linear DNG needs HDR from raw files.")
            from . import stacking
            return stacking.main(args.folders, args.stack, line_up=not args.no_line_up, comet_length=args.comet_length,
                                 fmt="dng" if args.dng else "tiff" if args.tiff else "jpeg",
                                 out_dir=args.out_dir, fast=args.fast_hdr)
        if args.batch:
            if not args.folders:
                ap.error("--batch needs at least one folder")
            return batch(args)
        if args.gui_smoke_test:
            from .gui import gui_smoke_test
            from .selftest import make_sequence
            with tempfile.TemporaryDirectory(prefix="tlstudio-gui-") as d:
                return gui_smoke_test(str(make_sequence(Path(d) / "seq", n=24)))
        from .gui import run_gui
        return run_gui(args.folders[0] if args.folders else None)
    except (KeyboardInterrupt, SystemExit):
        raise
    except BaseException:
        _fatal(traceback.format_exc(), gui)
        return 1


if __name__ == "__main__":
    sys.exit(main())
