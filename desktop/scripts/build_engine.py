"""Build the stacking engine (desktop/engine, in Rust) and put it where the app looks for it.

Run from the project root (needs Rust, https://rustup.rs):

    python scripts/build_engine.py

Output
    timelapse_studio/bin/timestack-engine(.exe)     git-ignored; build_app.py bundles it
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "timelapse_studio" / "bin"


def build() -> Path:
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / ("cargo.exe" if os.name == "nt" else "cargo"))
    cmd = [cargo, "build", "--release", "--locked", "-p", "timestack-engine", "--message-format", "json-render-diagnostics"]
    print("+", " ".join(cmd), flush=True)
    done = subprocess.run(cmd, cwd=ROOT.parent, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if done.returncode:
        raise SystemExit("The engine could not be built.")
    built = [m["executable"] for m in map(json.loads, done.stdout.splitlines())
             if m.get("executable") and m.get("target", {}).get("name") == "timestack-engine"]
    BIN.mkdir(exist_ok=True)
    out = BIN / Path(built[-1]).name
    out.unlink(missing_ok=True)
    shutil.copy2(built[-1], out)
    print(f"{out} ({out.stat().st_size / 1e6:.1f} MB)")
    return out


if __name__ == "__main__":
    build()
    sys.exit(0)
