"""Build the standalone app for this OS, test the frozen build, and archive it.

Run from the project root (needs `pip install pyinstaller` in the active environment, and Rust for the
stacking engine):

    python scripts/build_app.py                   # build + test + archive
    python scripts/build_app.py --skip-tests      # build + archive only
    python scripts/build_app.py --label macos-arm64

Output
    dist/TimelapseStudio/                         both executables + runtime (Windows, Linux)
    dist/TimelapseStudio.app                      macOS app bundle
    dist/TimelapseStudio-<version>-<label>.zip    Windows / macOS
    dist/TimelapseStudio-<version>-<label>.tar.gz Linux
"""
from __future__ import annotations

import argparse
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
WORK = ROOT / "build"
sys.path.insert(0, str(ROOT))
from timelapse_studio._version import __version__ as VERSION  # noqa: E402

IS_WIN, IS_MAC = sys.platform == "win32", sys.platform == "darwin"


def default_label() -> str:
    arch = platform.machine().lower()
    arch = {"amd64": "x64", "x86_64": "x64", "aarch64": "arm64", "arm64": "arm64"}.get(arch, arch)
    osname = "windows" if IS_WIN else "macos" if IS_MAC else "linux"
    return f"{osname}-{arch}"


def run(cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    return subprocess.run([str(c) for c in cmd], check=True, **kw)


def build(engine: bool = True) -> None:
    if engine:
        run([sys.executable, ROOT / "scripts" / "build_engine.py"])
    for p in (DIST / "TimelapseStudio", DIST / "TimelapseStudio.app"):
        if p.exists():
            shutil.rmtree(p)
    run([sys.executable, "-m", "PyInstaller", "--noconfirm", "--clean", "--distpath", DIST,
         "--workpath", WORK / "pyinstaller", ROOT / "packaging" / "timelapse_studio.spec"])
    # build/ holds an intermediate TimelapseStudio.exe that does NOT run on its own; don't leave it around.
    shutil.rmtree(WORK, ignore_errors=True)
    folder = DIST / "TimelapseStudio"
    if folder.exists():
        for name in ("LICENSE", "THIRD_PARTY_NOTICES.md", "ENGINE_LICENSES.txt"):
            shutil.copy2(ROOT / name, folder / name)
    if not IS_WIN and not IS_MAC:
        shutil.copy2(ROOT / "timelapse_studio" / "resources" / "icon.png", folder / "timelapse-studio.png")
        dst = folder / "install-desktop-entry.sh"
        shutil.copy2(ROOT / "packaging" / "linux" / "install-desktop-entry.sh", dst)
        dst.chmod(0o755)


def executables() -> tuple[Path, Path]:
    if IS_MAC:
        base = DIST / "TimelapseStudio.app" / "Contents" / "MacOS"
    else:
        base = DIST / "TimelapseStudio"
    ext = ".exe" if IS_WIN else ""
    return base / f"TimelapseStudio{ext}", base / f"tlstudio{ext}"


def test_frozen() -> None:
    gui, cli = executables()
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen")
    env.pop("TIMELAPSE_STUDIO_HOME", None)
    run([cli, "--version"], env=env, timeout=120)
    run([cli, "--self-test"], env=env, timeout=900)
    t0 = time.time()
    rc = subprocess.run([str(gui), "--gui-smoke-test"], env=env, timeout=600).returncode
    print(f"GUI executable smoke test: exit code {rc} ({time.time() - t0:.1f} s)", flush=True)
    if rc != 0:
        raise SystemExit("frozen GUI smoke test failed")


def archive(label: str) -> Path:
    stem = f"TimelapseStudio-{VERSION}-{label}"
    if IS_MAC:
        out = DIST / f"{stem}.zip"
        out.unlink(missing_ok=True)
        # ditto keeps the bundle's symlinks and code signatures intact (zipfile would not)
        run(["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", DIST / "TimelapseStudio.app", out])
        return out
    if IS_WIN:
        out = DIST / f"{stem}.zip"
        out.unlink(missing_ok=True)
        return Path(shutil.make_archive(str(DIST / stem), "zip", DIST, "TimelapseStudio"))
    out = DIST / f"{stem}.tar.gz"
    with tarfile.open(out, "w:gz") as tf:
        tf.add(DIST / "TimelapseStudio", arcname="TimelapseStudio")
    return out


def tree_size(p: Path) -> float:
    return sum(f.stat().st_size for f in p.rglob("*") if f.is_file() and not f.is_symlink()) / 1e6


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--label", default=default_label(), help="archive suffix, e.g. windows-x64 (default: this machine)")
    ap.add_argument("--skip-tests", action="store_true")
    ap.add_argument("--keep-engine", action="store_true",
                    help="use the stacking engine that is already in timelapse_studio/bin")
    ap.add_argument("--no-archive", action="store_true")
    args = ap.parse_args()
    t0 = time.time()
    build(engine=not args.keep_engine)
    if not args.skip_tests:
        test_frozen()
    app = DIST / ("TimelapseStudio.app" if IS_MAC else "TimelapseStudio")
    print(f"\nBuilt {app} ({tree_size(app):.0f} MB) in {time.time() - t0:.0f} s")
    if not args.no_archive:
        out = archive(args.label)
        print(f"Archive: {out} ({out.stat().st_size / 1e6:.0f} MB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
