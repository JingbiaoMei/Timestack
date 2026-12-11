#!/usr/bin/env bash
# Build the standalone app on macOS or Linux (Windows: build_exe.bat). Run from the project root:
#   scripts/build_app.sh [--skip-tests] [--label macos-arm64]
# Uses the run.sh environment (.venv-<os>, or $VENV), adds PyInstaller, then runs scripts/build_app.py.
set -euo pipefail
cd "$(dirname "$0")/.."
VENV="${VENV:-.venv-$(uname -s | tr '[:upper:]' '[:lower:]')}"
[ -x "$VENV/bin/python" ] || ./run.sh --version >/dev/null
"$VENV/bin/python" -m pip install --disable-pip-version-check -q "pyinstaller>=6.10"
exec "$VENV/bin/python" scripts/build_app.py "$@"
