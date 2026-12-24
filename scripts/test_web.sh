#!/usr/bin/env bash
# Tests the built web app (scripts/build_web.sh) in a real browser against the desktop engine.
#
#   scripts/test_web.sh [--browser chromium|firefox|webkit] [--channel chrome] [--shots DIR]
#
# Environment (all optional):
#   PYTHON            Python with playwright, numpy and Pillow (default: python3)
#   CARGO_TARGET_DIR  Rust build folder                        (default: target/ in the repository)
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked -p timestack-core --example stack
"${PYTHON:-python3}" web/tests/browser.py --stack "${CARGO_TARGET_DIR:-target}/release/examples/stack" "$@"
