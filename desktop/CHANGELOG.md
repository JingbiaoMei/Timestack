# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/),
and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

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
