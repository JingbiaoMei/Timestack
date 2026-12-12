#!/usr/bin/env bash
# Runs the engine and bridge tests on this computer.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace --release "$@"
