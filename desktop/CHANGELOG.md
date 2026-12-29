# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/),
and versions follow [Semantic Versioning](https://semver.org/).

## [0.4.1] - 2026-12-29

### Fixed
- **Nightscape works much better on real nights.** Bushes, bare trees and buildings are no longer taken for sky in
  part, and stars beside a tree are points instead of short trails. Faint distant ridges are followed better, and when
  the border is uncertain, the app asks you to check it.
- **Burnt-out lamps, windows and walls are white** in a Nightscape from raw files, not pink.
- **Nightscapes from portrait raw files are upright.** They came out sideways, and the app looked for the ground
  on the wrong side, unless the files were DNGs.
- Fewer coloured specks along the skyline, and less of a fine grid on brightly lit walls.

## [0.4.0] - 2026-12-29

### Added
- **HDR from raw files.** Raw files are developed and merged from the sensor's data instead of the JPEGs inside
  them, in the camera's own colours, with less noise and more detail near the sun. The result can also be a **linear
  DNG** to develop in Lightroom or another raw editor. **Use the JPEGs inside raw files (faster)** keeps the
  old way. From the command line: `--stack hdr`, with `--dng` or `--fast-hdr`.
- **Nightscape** (experimental): sharp stars and sharp ground from 10 to 30 raw files or JPEGs taken on a tripod
  at one exposure. **Correct the sky** paints over mistakes along the border without stacking again. From
  the command line: `--stack nightscape`. So far it has only been tried on simulated nightscapes and on star photos
  without ground. A faint distant ridge, almost as bright as the sky, can be taken for sky without a warning, and
  then looks blurred; **Correct the sky** can fix it.

### Changed
- In a folder with both, HDR and Nightscape take the raw files. The other kinds still take the JPEGs.

## [0.3.0] - 2026-12-26

### Added
- **Stack photos into one picture:** File → Stack photos, or the button on the start page. HDR, average, without
  passers-by, trails, comet trails and darkest, with the same engine as Timestack on Android and in the browser.
  - **HDR for whole folders:** photos shot with exposure bracketing are sorted into their sets, and each set becomes
    a picture.
  - **Line up the photos** taken by hand. Photos that show something else are left out, and the result says so.
    Photos blurred by camera shake count for less in HDR, and are named.
  - From JPEGs, or from the full-size JPEG inside raw files (ARW, NEF, CR2, DNG, PEF ...); to JPEG or 16-bit TIFF.
  - From the command line: `tlstudio --stack hdr FOLDER ...`, and `mean`, `median`, `lighten`, `comet`, `darken`.
- **Start page:** drop a folder (or a photo from it) anywhere on the window, choose one, or open one of the
  last six.
- **Undo and redo** (Ctrl+Z, Ctrl+Y) for the curve's settings and anchors.
- **Dark theme.** View → Theme: the same as the system (the default), light or dark. Exported charts stay light.
- The preview can also show **one picture with a line to drag** between original and corrected, or the
  corrected frame alone.

### Changed
- **The window fits smaller screens.** It could not be narrower than about 1,360 pixels, so it did not fit
  many laptops (1080p at 150 % scaling is 1,280 wide). The smallest size is now 960 x 600.
- The summary and **Render video** are always in view, below the settings. Rarely used settings are under
  **More settings**, which says so when one of them is changed. The video's file is under Output.
- The checks fold into one line when all pass, and show every line otherwise.
- **Analyze** is now **Reload**: opening a folder has always analysed it.
- While it renders, the progress is large, with the percentage in the window's title.

### Fixed
- The brightness and correction charts line up frame by frame, and their key no longer covers the curve.
- The app follows a dark system theme everywhere; the chart and the check colours were made for a light one.

## [0.2.1] - 2026-12-25

### Changed
- Timelapse Studio now lives in the [Timestack repository](https://github.com/JingbiaoMei/Timestack), in `desktop/`. **Help → Project page**
  opens it there.

### Fixed
- **Adobe RGB photos straight from a camera** often carry no colour profile, only a mark in their EXIF. They
  were treated as sRGB (with a warning), so their videos looked muted. They are now converted like photos
  with an embedded profile. Folders of such photos are measured again the first time they are opened.

## [0.2.0] - 2026-12-11

### Added
- **16-bit TIFF and PNG input at full precision.** Pillow alone keeps only the high byte of 16-bit RGB
  files, so these frames are now decoded by the bundled ffmpeg (uncompressed, LZW, Deflate and PackBits
  TIFF; RGB, RGBA and greyscale), measured and corrected in floating point, and rounded once at the end
  to the output bit depth. Embedded colour profiles (ProPhoto RGB, Adobe RGB, Display P3, ...) are
  converted to sRGB in floating point too. A new "Bit depth" check shows which path a folder takes.
- **Render sidecar** `<video>.tls.json` next to every video: the source folder (as a relative path), frame
  count, first and last frame, capture times, the deflicker and output settings, and the files written.
  It is versioned and documented in [docs/sidecar-format.md](docs/sidecar-format.md), so other tools can
  link a clip back to its frames.
- Self-test checks for both (8 checks instead of 6).

### Fixed
- TIFF frames with an EXIF rotation were rotated twice with Pillow 13, which rotates TIFFs itself on
  load. The app now detects this behaviour and rotates once, with any Pillow version.

### Changed
- Brightness measurements of 16-bit frames cached by 0.1.x are taken again once (they were measured
  at 8 bits); everything else in the cache is reused.

## [0.1.0] - 2026-12-10

First public release.

### Added
- Interactive deflicker: brightness chart with a robust, smooth target curve (smoothness, trend,
  monotonic penalty, outlier rejection, strength, max correction), draggable anchors, and a
  before/after preview with playback.
- Video export through the bundled ffmpeg: H.264 / H.265 (8-bit) and ProRes 422 HQ (10-bit, rendered
  from a 16-bit pipeline). BT.709 tags, NTSC frame rates (23.976 / 29.97 / 59.94) as exact rationals.
- Batch mode: `tlstudio --batch FOLDER...` uses each folder's saved settings.
- `tlstudio --self-test`: an end-to-end check of the installation, printing every component version.
- Pre-flight checks: readability, aspect ratio, resolution, numbering gaps, colour profile.
- Colour management: frames that embed Adobe RGB, Display P3 or another non-sRGB profile are converted to sRGB.
- Standalone apps for Windows (x64), macOS (Apple Silicon and Intel) and Linux (x64), each with a GUI
  executable and a console executable (`tlstudio`), plus a pip package (`timelapse-studio`).
- App icon, crash log, and a rotating log file in the platform's standard log folder.

### Changed (since the pre-release builds)
- The correction is applied before downscaling, which avoids 8-bit histogram gaps (banding) in skies.
- Videos are written to `<name>.partial.<ext>` and renamed when complete: a cancelled or failed render
  never leaves a broken file, and never destroys an existing video.
- Closing the window during a render cancels it and waits for ffmpeg to stop.
- Preview thumbnails stay on disk instead of in memory, and the cache is no longer rewritten every 15 s.
- Settings and logs moved to per-user folders (`%LOCALAPPDATA%\TimelapseStudio`,
  `~/Library/Application Support/TimelapseStudio`, `~/.local/share/timelapse-studio`).
- Dependency on `PySide6-Essentials` instead of the full `PySide6`, which makes installs and the apps smaller.
