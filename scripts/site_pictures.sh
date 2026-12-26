#!/usr/bin/env bash
# Makes the pictures and the video of the showcase page (site/media/) from simulated photos, with
# Timestack's own engine. They are kept in the repository; run this only to change them.
#
#   scripts/site_pictures.sh
#
# Needs Rust, ffmpeg, and Python 3 with numpy and Pillow.
#
# Environment (all optional):
#   PYTHON            Python with numpy and Pillow       (default: python3)
#   CARGO_TARGET_DIR  Rust build folder                  (default: target/ in the repository)
#   WORK              where the simulated photos are kept (default: output/site-photos)
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
PYTHON="${PYTHON:-python3}"
WORK="${WORK:-output/site-photos}"
media=site/media
mkdir -p "$media" "$WORK"

cargo build --release --locked -p timestack-core --example stack
stack="${CARGO_TARGET_DIR:-target}/release/examples/stack"

frames() { # folder, scene, options of demo_frames.py
  [ -d "$WORK/$1" ] || "$PYTHON" scripts/demo_frames.py "$2" "${@:3}" --size 1600x900 --quality 92 --out "$WORK/$1"
}
frames night night --frames 48
frames night-long night --frames 120
frames square square --frames 30
frames valley valley

# The square without its people: from the first photo alone to all 30.
for n in 3 5 8 12 20 30; do
  "$stack" --mode median --out "$WORK/square-$n.jpg" $(ls "$WORK"/square/*.jpg | head -"$n") > /dev/null
done
"$stack" --mode mean --out "$WORK/square-average.jpg" "$WORK"/square/*.jpg > /dev/null

# The valley, by hand: the exposure in the middle, then the others in the order they were taken.
v=("$WORK"/valley/*.jpg)
for n in 2 3 4 5; do
  "$stack" --mode hdr --line-up --out "$WORK/valley-$n.jpg" "${v[@]:0:$n}" > /dev/null
done

"$stack" --mode lighten --out "$WORK/trails.jpg" "$WORK"/night/*.jpg > /dev/null
"$stack" --mode comet --length 30 --video "$WORK/comet.y4m" --video-size hd --fps 24 --out "$WORK/comet.jpg" "$WORK"/night-long/*.jpg > /dev/null
ffmpeg -loglevel error -y -i "$WORK/comet.y4m" -vf scale=1280:-2 -c:v libx264 -preset slow -crf 25 -pix_fmt yuv420p \
  -colorspace bt709 -color_primaries bt709 -color_trc bt709 -movflags +faststart -an "$media/comet.mp4"
rm "$WORK/comet.y4m"

"$PYTHON" - "$WORK" "$media" <<'PY'
import pathlib, shutil, sys
from PIL import Image
work, media = map(pathlib.Path, sys.argv[1:])

def save(source, name, width, quality):
    im = Image.open(source).convert("RGB")
    im.resize((width, round(im.height * width / im.width)), Image.LANCZOS).save(media / f"{name}.webp", quality=quality, method=6)

for folder, width, quality in (("night", 1600, 62), ("night-small", 960, 62)):
    shutil.rmtree(media / folder, ignore_errors=True)
    (media / folder).mkdir()
    for i, f in enumerate(sorted((work / "night").glob("*.jpg")), 1):
        save(f, f"{folder}/{i:02}", width, quality)
save(work / "square/square_0001.jpg", "square-1", 1280, 74)
for n in (3, 5, 8, 12, 20, 30, "average"):
    save(work / f"square-{n}.jpg", f"square-{n}", 1280, 74)
exposures = sorted((work / "valley").glob("*.jpg"))
save(exposures[0], "valley-1", 1280, 78)
for n in (2, 3, 4, 5):
    save(work / f"valley-{n}.jpg", f"valley-{n}", 1280, 78)
for i, f in enumerate(exposures, 1):
    save(f, f"exposure-{i}", 240, 70)
save(work / "comet.jpg", "comet", 1280, 74)
save(work / "trails.jpg", "trails", 1600, 74)
PY
du -sh "$media" | cut -f1 | sed "s|^|$media: |"
