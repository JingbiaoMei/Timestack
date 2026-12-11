#!/usr/bin/env bash
# Timelapse Studio launcher for macOS / Linux, running from source.
# The first run creates a private environment (.venv-<os>) and installs the packages; later runs start
# straight away, and the packages are updated when requirements.txt changes.
#   ./run.sh                 open the app
#   ./run.sh /path/to/seq    open the app on a folder
#   ./run.sh --batch DIR...  render without the GUI (see ./run.sh --help)
# Environment: PYTHON=python3.12 to choose the interpreter, VENV=dir to choose the environment folder.
set -euo pipefail
cd "$(dirname "$0")"
VENV="${VENV:-.venv-$(uname -s | tr '[:upper:]' '[:lower:]')}"   # per-OS: never clashes with Windows' .venv

if [ ! -x "$VENV/bin/python" ]; then
  py="${PYTHON:-}"
  if [ -z "$py" ]; then
    for c in python3.13 python3.12 python3.14 python3.11 python3.10 python3; do
      if command -v "$c" >/dev/null && "$c" -c 'import sys; sys.exit(sys.version_info < (3, 10))' 2>/dev/null; then
        py="$c"; break
      fi
    done
  fi
  if [ -z "$py" ]; then
    echo "Python 3.10 or newer is required (macOS: https://www.python.org/downloads/ or 'brew install python@3.12';" >&2
    echo "Linux: your package manager, e.g. 'sudo apt install python3 python3-venv')." >&2
    exit 1
  fi
  echo "Setting up Timelapse Studio with $py (first run only)..."
  "$py" -m venv "$VENV"
fi
if ! cmp -s requirements.txt "$VENV/.installed"; then
  "$VENV/bin/python" -m pip --version >/dev/null 2>&1 || "$VENV/bin/python" -m ensurepip --upgrade
  "$VENV/bin/python" -m pip install --disable-pip-version-check --upgrade pip
  "$VENV/bin/python" -m pip install --disable-pip-version-check -r requirements.txt
  cp requirements.txt "$VENV/.installed"
fi
exec "$VENV/bin/python" launch.py "$@"
