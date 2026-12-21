#!/usr/bin/env bash
# Stacks a nightscape from raw files on this computer, with the engine the app will use (v2, being
# built): the sky lined up on the stars, the ground as taken.
#
#   scripts/nightscape_desktop.sh [--out DIR] [--mask FILE.jpg] [--feather PX] [--gain G] [--look]
#                                 [--align-only] [--keep-cache] RAW ...
#
# Results default to output/nightscape/: sky.tif and ground.tif (16-bit sRGB), JPEG previews,
# report.json, and nightscape.tif when a mask is given (white for sky, black for ground). The
# developed frames are cached in DIR/cache while it runs (366 MB each for 61 MP); a folder on a fast
# local disk makes it quicker. --look saves each frame's stars, marked green where they matched.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo run --quiet --release -p nightstack-core --example nightscape -- "$@"
