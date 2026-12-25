"""Regenerate docs/screenshot.png from a real sequence (run from the project root):

    python scripts/screenshot.py "E:\\path\\to\\sequence" --frame 180 --anchors 20:117 372:99

Opens the folder (its saved curve settings are used), optionally adds anchors, switches the output to
4K, and saves a window capture. Nothing is written to the sequence's saved settings. Set
QT_QPA_PLATFORM=offscreen to capture without showing a window.
"""
import argparse
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("folder")
    ap.add_argument("--frame", type=int, default=0)
    ap.add_argument("--anchors", nargs="*", default=[], help="FRAME:BRIGHTNESS pairs")
    ap.add_argument("--size", default="1560x960")
    ap.add_argument("--out", default=str(ROOT / "docs" / "screenshot.png"))
    args = ap.parse_args()

    from timelapse_studio.gui import MainWindow, make_app

    MainWindow.save_project = lambda self: None       # never touch the sequence's settings (timers included)
    app = make_app()
    w = MainWindow(args.folder)
    w.theme = "light"
    w.apply_theme()
    w.resize(*(int(v) for v in args.size.split("x")))
    w.show()
    t0 = time.time()
    while (w.analysis is None or w._task) and time.time() - t0 < 600:
        app.processEvents()
        time.sleep(0.02)
    if w.analysis is None or not w.analysis.frames:
        print("analysis failed")
        return 1
    for spec in args.anchors:
        fr, y = spec.split(":")
        w._make_anchor(int(fr), float(y))
    w._out_auto = True
    w.size_combo.setCurrentIndex(0)                   # 4K UHD
    w.refit()
    w.fit_view()
    w.set_frame(args.frame, force=True)
    t1 = time.time()
    while time.time() - t1 < 1.0:
        app.processEvents()
        time.sleep(0.02)
    w.info_lbl.setText(w._frame_info(w.cur))         # a stray hover event may have changed it
    app.processEvents()
    w.grab().save(args.out)
    print(f"saved {args.out}")
    w.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
