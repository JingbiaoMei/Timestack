# Timelapse Studio

[![CI](https://github.com/JingbiaoMei/Timestack/actions/workflows/desktop.yml/badge.svg)](https://github.com/JingbiaoMei/Timestack/actions/workflows/desktop.yml)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)

Deflicker a timelapse image sequence and export it as a video. An interactive brightness chart shows the
measured brightness of every frame and the smooth target curve; you tune the curve with a few sliders or
by dragging anchors, check the result in a before / after preview, and render H.264, H.265 or ProRes.
Built for large backlogs: settings are saved per folder and whole lists of folders render from the
command line. It also [stacks photos into one picture](#stacking-photos): HDR, average, without passers-by, star
trails.

![Timelapse Studio](docs/screenshot.png)

- **Input:** a folder of exported frames (JPEG / TIFF / PNG), e.g. a Lightroom export. 16-bit TIFF and PNG
  frames are processed at full 16-bit precision.
- **Output:** a video (H.264 / H.265 MP4, or ProRes 422 HQ MOV for further editing), plus the brightness
  chart (.png) and per-frame data (.csv).
- **Checks before processing:** unreadable or truncated files, aspect ratio, mixed resolutions, gaps in the
  numbering, colour profile (Adobe RGB / Display P3 frames are converted to sRGB, also camera files that only say Adobe RGB in their EXIF).
- **Runs on** Windows, macOS and Linux.

Part of the [Timestack](../README.md) family, which makes the same stacks in the browser and on Android.

## Download

Get the latest version, [**0.3.0**](https://github.com/JingbiaoMei/Timestack/releases/tag/desktop-v0.3.0). No Python needed:

| System | Download | First start |
|---|---|---|
| Windows 10 / 11 (x64) | `TimelapseStudio-<version>-windows-x64.zip` | Unzip anywhere and run `TimelapseStudio.exe`. Keep the whole folder together. |
| macOS 14+ (Apple Silicon) | `TimelapseStudio-<version>-macos-arm64.zip` | Unzip, drag *TimelapseStudio* to Applications, open it. |
| macOS 14+ (Intel) | `TimelapseStudio-<version>-macos-x64.zip` | As above. |
| Linux x64 (Ubuntu 22.04+ or similar) | `TimelapseStudio-<version>-linux-x64.tar.gz` | `tar xzf TimelapseStudio-*.tar.gz && ./TimelapseStudio/TimelapseStudio`. Run `./install-desktop-entry.sh` in that folder to add a menu entry. |

**Security prompts on first start.** The downloads aren't code-signed yet, so the operating system asks
once:

- **Windows** "Windows protected your PC": click **More info → Run anyway**.
- **macOS** "Apple could not verify ...": open **System Settings → Privacy & Security**, scroll down, click
  **Open Anyway**. In a terminal, this does the same: `xattr -dr com.apple.quarantine /Applications/TimelapseStudio.app`.
- **Linux** on X11 needs `libxcb-cursor0` (`sudo apt install libxcb-cursor0`); most desktops already have it.

Each download also contains **`tlstudio`**, the command-line tool for batch rendering
(`tlstudio --batch FOLDER ...`, see below) and for checking an installation (`tlstudio --self-test`).
On macOS it is inside the app: `/Applications/TimelapseStudio.app/Contents/MacOS/tlstudio`.

### Install with pip (any system with Python 3.10+)

Not on PyPI yet. Install the wheel from the [release](https://github.com/JingbiaoMei/Timestack/releases/tag/desktop-v0.3.0):

```
pipx install https://github.com/JingbiaoMei/Timestack/releases/download/desktop-v0.3.0/timelapse_studio-0.3.0-py3-none-any.whl
timelapse-studio                     # the app
tlstudio --help                      # batch rendering, self-test
```

(`pip install` works the same way, ideally inside a virtual environment.)

### Run from source

```
git clone https://github.com/JingbiaoMei/Timestack.git
cd Timestack/desktop
```

- **Windows:** double-click `run_windows.bat`. The first run creates a private `.venv` folder and installs
  the packages (a few minutes); later runs start straight away. Drag a sequence folder onto it to open
  that folder directly.
- **macOS / Linux:** `./run.sh` (creates `.venv-darwin` / `.venv-linux` the same way).

ffmpeg is included through the `imageio-ffmpeg` package; you don't need to install it. Stacking photos needs one
more step, as its engine is written in Rust: install [Rust](https://rustup.rs) and run
`python scripts/build_engine.py`. The same goes for an install with pip; the ready-made downloads have it inside.

---

## Using it

1. **Drop the folder** on the window, or choose it. Every frame's brightness is measured (about 30 s for
   400 × 50 MP frames; cached, so reopening is instant). **Checks** says whether anything looks wrong.
2. **Tune the target curve** (blue line) on the chart. The grey line is the measured brightness; the lower
   chart shows how much each frame will be changed, in stops (EV).
3. **Preview** before and after: side by side, as one picture with a line to drag, or the corrected frame alone.
   Click the chart to jump to a frame, press **Space** to play, use the **Left / Right** arrow keys to step
   through frames.
4. **Render video.** Frames are resized, corrected and streamed straight into ffmpeg; nothing temporary is
   written to disk. The video appears under its final name only when it is complete.

### Curve controls

| Control | What it does |
|---|---|
| **Trend** | Overall direction of the light: Auto, getting darker (sunset), getting brighter (sunrise), or no constraint. |
| **Smoothness** | Brightness changes faster than about N frames are treated as flicker. Higher = smoother curve. Default 120 frames (4 s at 30 fps). |
| **Keep monotonic** | Penalty for the curve reversing direction, e.g. a sunset brightening again because a cloud moved. 0 = follow the light freely; 50 (default) = mostly one-way, small reversals allowed; 100 = strictly one-way. |
| **Ignore outliers** | How strongly single odd frames (exposure jumps) are ignored when fitting. Ignored frames are circled in red. |
| **Strength** | Percentage of the correction applied. |
| **Max correction** (More settings) | Largest change any frame can get, in EV. |
| **Method** (More settings) | *Exposure gain* behaves like changing the shutter speed (right for aperture / exposure flicker). *Midtones curve* never clips highlights. |

### Anchors (keyframes) on the chart

- **Double-click** the chart: add an anchor at that frame and brightness.
- **Drag** an anchor: the target curve passes through it and updates live.
- **Right-click** an anchor: delete it. **Ctrl+Z** takes any change of the curve back.

Use anchors to keep the end of a sunset dark, lift a dip, or pin the start brightness.

### Output

Defaults: 30 fps, 3840 × 2160, H.264, CRF 16 (visually lossless), encoder speed "veryfast".
Choose **ProRes 422 HQ** if you will grade or edit the clip further in Premiere / Resolve: it is rendered
from a 16-bit pipeline into 10-bit video. 16-bit TIFF / PNG frames are corrected in floating point for every
codec. If the frames' aspect ratio differs from the output, choose crop to fill, fit with black bars, or
stretch. Optionally also save the corrected frames as JPEGs.

---

## Stacking photos

![Five exposures of a valley, merged into one HDR picture](docs/stacking.png)

**File → Stack photos** (or the button on the start page) turns many photos into one picture:

| Kind | What it does |
|---|---|
| **HDR** | Different exposures of the same view in one natural-looking picture. |
| **Average** | Less noise, silky water, smooth clouds. |
| **Without passers-by** | Keeps what most of the photos show, so people and cars disappear. Up to 256 photos. |
| **Trails**, **Comet trails** | Stars and lights draw their paths; comet trails fade. |
| **Darkest** | Passing lights disappear. |
| **Nightscape** (next version, experimental) | Sharp stars and sharp ground, from 10 to 30 photos on a tripod at one exposure. |

- **Drop photos or a folder** on the window: JPEGs, or raw files (ARW, NEF, CR2, DNG, PEF and others built like
  them). Of a raw file, the full-size JPEG that the camera put inside is used.
- **From the next version, HDR and Nightscape develop the raw files themselves.** HDR can then also be saved as a linear
  DNG, to develop in a raw editor. Tick **Use the JPEGs inside raw files (faster)** for the old way.
- **For HDR, a whole folder can hold many sets.** Photos shot with exposure bracketing are sorted into their sets,
  and each becomes a picture. Untick a set, or a photo in it, to leave it out.
- **Line up the photos** fits photos taken by hand to each other. A photo that shows something else is left out. Photos
  from a tripod stay exactly as they are.
- The result says which photos were left out and why, and which were blurred by camera shake.
- Pictures are JPEGs, or 16-bit TIFFs for further editing, with the camera's details and colour profile. Nothing is
  overwritten.

Five handheld photos of 61 megapixels take about 5 seconds on a 12-core computer, and about 3 GB of memory. From raw
files they take about 15 seconds.

From the command line, each folder is one job:

```
tlstudio --stack hdr "E:\trip\day1"                 every set of exposures in the folder
tlstudio --stack mean "E:\river" "E:\lake" --tiff    one 16-bit picture per folder
tlstudio --stack lighten "E:\stars" --out-dir "E:\pictures"
tlstudio --stack hdr "E:\trip\day1" --dng           next version: linear DNGs, from raw files
tlstudio --stack hdr "E:\trip\day1" --fast-hdr      next version: from the JPEGs inside the raw files
tlstudio --stack nightscape "E:\night"              next version: sharp stars and sharp ground
```

---

## Batch processing (large backlogs)

Tune a few sequences in the app if you like (settings are saved per folder), then render everything
without the GUI. Each folder uses its saved settings, or the defaults if it was never opened.

```
tlstudio --batch "E:\seq1" "E:\seq2" "E:\seq3"
tlstudio --batch "E:\seq1" --size 1920x1080 --codec h265 --out-dir "E:\videos"
tlstudio --help                      all options
```

Use `tlstudio.exe` from the Windows download, `tlstudio` after a pip install, or, from source,
**drag folders onto `batch_render.bat`** (Windows) / `./run.sh --batch ...` (macOS / Linux).
A folder whose checks fail (for example the wrong aspect ratio) is skipped unless you add `--force`.

---

## How the deflicker works

1. **Measure:** mean luminance of each frame (from a fast 1/8-scale JPEG decode and its luma histogram).
2. **Fit a target curve** `t` that minimises

   - `sum w_i (x_i - t_i)^2`: stay close to the measured brightness `x`
   - `+ lambda_smooth * sum (second difference of t)^2`: smoothness (Whittaker smoother; lambda is set from the "N frames" window)
   - `+ lambda_mono * sum (steps of t in the wrong direction)^2`: soft monotonic penalty
   - `+ big weight * sum (t_k - anchor_k)^2`: your anchors

   The weights `w_i` come from robust (Huber) reweighting, so exposure-jump frames and cloud dips stop
   pulling the curve. Every iteration is one banded linear solve, so even 10,000 frames refit in
   milliseconds and the chart updates while you drag.
3. **Correct:** each frame gets a gain (or a midtones gamma) chosen from its histogram so that its mean
   brightness lands exactly on the target, with highlight clipping accounted for. Colour ratios are preserved.
4. **Encode:** BT.709-tagged H.264 / H.265 / ProRes via ffmpeg.

More detail, including measured accuracy on real footage: [docs/deflicker-algorithm.md](docs/deflicker-algorithm.md).

---

## Files it creates

- `<input>/_timelapse_studio/`: brightness cache, preview thumbnails and your settings for that folder
  (in the per-user folder below if the input folder is read-only). Safe to delete.
- Next to the video: `<name>_brightness.png` (chart), `<name>_brightness.csv` (per-frame original /
  target / result brightness, EV correction, outlier weight) and `<name>.<ext>.tls.json` (where the video
  came from and how it was made: source folder, frames, settings; see
  [docs/sidecar-format.md](docs/sidecar-format.md)).
- Per-user settings and logs (**Help → Open log folder**):

  | System | Settings | Log |
  |---|---|---|
  | Windows | `%LOCALAPPDATA%\TimelapseStudio` | `%LOCALAPPDATA%\TimelapseStudio\logs` |
  | macOS | `~/Library/Application Support/TimelapseStudio` | `~/Library/Logs/TimelapseStudio` |
  | Linux | `~/.local/share/timelapse-studio` | `~/.local/state/timelapse-studio` |

## Troubleshooting

- **Check the installation:** `tlstudio --self-test` renders a small synthetic sequence with every codec and
  prints the version of every component. Please include its output in bug reports.
- **"Python is required"** (run_windows.bat): install Python 3.10+ and tick *Add python.exe to PATH*, or
  use the ready-made download instead.
- **The app doesn't start:** the reason is in `crash.log` / `timelapse_studio.log` in the log folder above.
- **Windows: nothing happens when starting an .exe in a `build` folder:** that's an intermediate build
  file. The working app is `dist\TimelapseStudio\TimelapseStudio.exe` (and `build_exe.bat` now deletes `build\`).
- **A frame can't be read:** it is reported in the Checks panel and left out of the analysis. During
  rendering, a frame that fails to read (after retries) is replaced by the previous frame and listed when
  the render finishes.
- **Reset everything for a folder:** delete its `_timelapse_studio` subfolder.

## Questions and bug reports

- Questions and ideas: [open an issue](https://github.com/JingbiaoMei/Timestack/issues/new/choose).
- Bugs: the same, with the output of
  `tlstudio --self-test` and the log file (**Help → Open log folder**).

## Building the apps yourself

Building needs Rust as well as Python, for the stacking engine.

- **Windows:** `build_exe.bat` → `dist\TimelapseStudio\` and a zip.
- **macOS / Linux:** `scripts/build_app.sh` → `dist/TimelapseStudio.app` (macOS) or `dist/TimelapseStudio/`
  and an archive.

Both run `scripts/build_app.py`, which builds with PyInstaller (`packaging/timelapse_studio.spec`),
self-tests the frozen app and archives it. Releases are built by GitHub Actions; see
[docs/RELEASING.md](docs/RELEASING.md).

**Development:** `pip install -e ".[dev]"`, then `pytest` and `ruff check .` (or `scripts/test.sh`).

## Licence

MIT, see [LICENSE](LICENSE). The downloads bundle Qt / PySide6 (LGPL-3.0), FFmpeg (GPL-3.0) and other
components under their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
