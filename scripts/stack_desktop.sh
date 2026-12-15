#!/usr/bin/env bash
# Stacks JPEGs on this computer with the same engine as the app. Prints a JSON report.
#
#   scripts/stack_desktop.sh [--mode lighten|comet|mean] [--length FRAMES] [--out FILE.jpg|.tif]
#                            [--quality Q] [--preview FILE.jpg] FILE ...
#
# Results default to output/stack.jpg.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p output
args=("$@")
[[ " $* " == *" --out "* ]] || args=(--out output/stack.jpg "${args[@]}")
cargo run --quiet --release -p nightstack-core --example stack -- "${args[@]}"
