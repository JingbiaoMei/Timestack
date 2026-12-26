#!/usr/bin/env bash
# Builds the web app: the Rust engine as WebAssembly, and the page around it, into web/dist/. That
# folder is all there is to it: any web server, or GitHub Pages, can serve it as it is.
#
#   scripts/build_web.sh [--serve [PORT]]      (default port: 8080)
#
# Needs Rust with the target wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown) and
# Python 3 with numpy and Pillow, which draw the sample photos (kept in output/ between builds).
#
# Environment (all optional):
#   PYTHON            Python with numpy and Pillow  (default: python3)
#   CARGO_TARGET_DIR  Rust build folder             (default: target/ in the repository)
set -euo pipefail
cd "$(dirname "$0")/.."

serve=
case "${1:-}" in
  "") ;;
  --serve) serve="${2:-8080}" ;;
  *) sed -n 2,15p "$0"; exit 2 ;;
esac
PYTHON="${PYTHON:-python3}"
export PATH="$HOME/.cargo/bin:$PATH"

RUSTFLAGS="-C target-feature=+simd128" cargo build --release --locked --target wasm32-unknown-unknown -p timestack-web

dist=web/dist
rm -rf "$dist"
mkdir -p "$dist/samples"
cp -r web/index.html web/css web/js web/images web/licenses.txt "$dist/"
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/timestack_web.wasm" "$dist/engine.wasm"
"$PYTHON" scripts/web_words.py "$dist/words"

samples=output/web-samples
if [ ! -d "$samples" ] || [ scripts/demo_frames.py -nt "$samples" ]; then
  rm -rf "$samples"
  "$PYTHON" scripts/demo_frames.py night --frames 40 --size 1080x608 --quality 78 --out "$samples/night"
  "$PYTHON" scripts/demo_frames.py square --frames 16 --size 1080x608 --quality 78 --out "$samples/square"
  "$PYTHON" scripts/demo_frames.py valley --size 1080x608 --quality 84 --out "$samples/valley"
  touch "$samples"
fi
cp -r "$samples"/* "$dist/samples/"
"$PYTHON" - "$dist/samples" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
(root / "samples.json").write_text(json.dumps({d.name: {"photos": sorted(p.name for p in d.glob("*.jpg"))} for d in root.iterdir() if d.is_dir()}))
PY
du -sh "$dist" | cut -f1 | sed "s|^|$dist: |"

if [ -n "$serve" ]; then
  echo "http://localhost:$serve"
  exec "$PYTHON" -m http.server "$serve" --bind 127.0.0.1 --directory "$dist"
fi
