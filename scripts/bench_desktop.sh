#!/usr/bin/env bash
# The step 0 timings on this computer, for comparison with a phone. Prints a JSON report.
#
#   scripts/bench_desktop.sh [--heat SECONDS] [--storage-mb MB] [FILE ...]
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo run --quiet --release -p nightstack-core --example bench -- "$@"
