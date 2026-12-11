#!/usr/bin/env bash
# Run the test suite and the linter from the project root:  scripts/test.sh [pytest args]
# Uses $VENV if set (default: the run.sh environment, .venv-<os>).
set -euo pipefail
cd "$(dirname "$0")/.."
VENV="${VENV:-.venv-$(uname -s | tr '[:upper:]' '[:lower:]')}"
[ -x "$VENV/bin/python" ] || ./run.sh --version >/dev/null
"$VENV/bin/python" -m pip install --disable-pip-version-check -q pytest ruff
export QT_QPA_PLATFORM="${QT_QPA_PLATFORM:-offscreen}"
"$VENV/bin/python" -m ruff check .
"$VENV/bin/python" -m pytest "$@"
