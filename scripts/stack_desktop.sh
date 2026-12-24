#!/usr/bin/env bash
# Stacks JPEGs on this computer with the same engine as the app. Prints a JSON report.
#
#   scripts/stack_desktop.sh [--mode lighten|comet|mean|latest|darken|median] [--length FRAMES]
#                            [--out FILE.jpg|.tif] [--quality Q] [--preview FILE.jpg]
#                            [--video FILE.y4m] [--video-size 4k|hd] [--fps N] [--plain]
#                            [--decode-mb MB] [--frame-dir DIR] FILE ...
#
# median (without passers-by) keeps every decoded photo in --frame-dir (the system's temporary
# folder unless set) until it is finished: width x height x 3 bytes each.
# Results default to output/stack.jpg. --video writes the frames the app gives the phone's video
# encoder, uncompressed (about 12 MB a frame at 4K); see core/examples/stack.rs to make an MP4.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p output
args=("$@")
[[ " $* " == *" --out "* ]] || args=(--out output/stack.jpg "${args[@]}")
cargo run --quiet --release -p timestack-core --example stack -- "${args[@]}"
