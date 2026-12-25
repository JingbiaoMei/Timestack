# Deflicker algorithm (reference)

How Timelapse Studio measures, fits and corrects brightness. Written to be reusable by other projects
(e.g. the planned all-in-one photo studio). Code: `timelapse_studio/engine.py`.

## 1. Measuring brightness

- Decode each JPEG at **1/8 scale** with `im.draft("RGB", size // 8)`, convert to L, take the 256-bin luma
  histogram. The mean brightness is `hist @ arange(256)`. 400 × 51 MP frames take about 30 s.
- **Do not use `draft("L")`.** Decoding straight to luma through the JPEG draft path gave wrong values.
- Frames with an embedded non-sRGB ICC profile, or marked as Adobe RGB in their EXIF only, are converted to sRGB first (Little CMS, relative
  colorimetric + black-point compensation). Measurement and output then match the BT.709 video.
- **16-bit TIFF / PNG** (0.2.0+): Pillow would keep only the high byte, so these frames are decoded by
  ffmpeg at full precision, area-downscaled to 1/8 in the same call, converted to sRGB in floating point
  (matrix/TRC profiles; LUT-based profiles fall back to the 8-bit Little CMS path and are flagged by the
  "Bit depth" check), and the luma (Pillow's "L" weights 0.299 / 0.587 / 0.114) is **rounded** into the 256
  bins instead of truncated.
- The histogram, not only the mean, is cached: the correction solver needs it (section 3).
- Cache: `<folder>/_timelapse_studio/cache.npz` holds the index (name, mtime, size, histogram, thumbnail
  offset/length, version), and `thumbs-N.bin` is an append-only blob of 640 px preview JPEGs. An entry is
  reused while mtime and size are unchanged. A stale blob is compacted into a *new* file, so an open
  window never reads a rewritten one.

## 2. Target curve

The target `t` minimises

```
  sum_i w_i (x_i - t_i)^2                         data: stay close to the measured brightness x
+ lam_s * ||D2 t||^2                              smoothness (Whittaker smoother)
+ lam_m * sum_i max(0, -s (t_{i+1} - t_i))^2       soft monotonic penalty, s = +1 brighter / -1 darker
+ 1e5 * sum_k (t_k - anchor_k)^2                  user anchors (keyframes)
```

| Parameter | Formula | Meaning |
|---|---|---|
| `lam_s` | `(smooth_frames / (2*pi))^4` | Whittaker cut-off period ≈ `smooth_frames` frames |
| `lam_m` | `10^(0.2 + 6 * mono / 100)`, 0 if mono = 0 | 50 → ~1600 (small reversals allowed), 100 → ~1.6e6 (practically strict) |
| Huber threshold `c` | `6 - 5 * outliers / 100` robust sigmas | sigma = 1.4826 × MAD of residuals |
| Direction "auto" | median of the first 10 % vs the last 10 % of frames | a difference under 2 % of the median → no direction |

**Solver.** Iteratively reweighted least squares. Each iteration is one `scipy.linalg.solveh_banded`
pentadiagonal solve; the monotonic penalty uses an active set (the steps currently in the wrong direction).
The loop stops when neither the weights nor the active set change and the curve moved less than 1e-4.
A refit of 10,000 frames takes about 6 ms, fast enough to refit live while an anchor is dragged.

**Defaults:** smooth 120 frames, monotonic 50, outliers 50, strength 100 %, max correction 1.0 EV,
method "gain", direction auto.

## 3. Correction

- Per-frame **gain** `k` applied to gamma-encoded 8-bit values. This equals a linear-light exposure gain
  of `k^2.2` and keeps colour ratios. The alternative **midtones gamma** never clips highlights.
- Before solving, the target / original ratio is clamped to `2^(±max_ev / 2.2)` and raised to
  `strength / 100`.
- `k` is found by **bisection on the histogram** (36 steps in log space), so the predicted mean, including
  highlight clipping at 255, lands exactly on the goal. All frames are solved at once, vectorised.
- EV shown = `2.2 * log2(result / original)`.
- Applied with a Pillow `point()` lookup table on the decoded frame **before** the LANCZOS downscale, so
  the rounding gaps a gain leaves in an 8-bit histogram are averaged away. ProRes output uses a float
  pipeline instead (per-channel "F" resize, float correction, `rgb48le` into ffmpeg). It costs about 1.6×
  the CPU time, and its brightness is within 0.1 level of the prediction.

## 4. Rendering

- Decode with `draft` at the smallest JPEG scale ≥ the output size, LANCZOS resize, crop / fit / stretch.
- 16-bit frames: ffmpeg resizes to the fitted size while decoding (Lanczos, `accurate_rnd`), then the
  correction runs in float and the result is rounded once, to 8 bits (H.264 / H.265) or 16 bits (ProRes).
- Stream raw RGB into ffmpeg (imageio-ffmpeg binary). Filter
  `scale=out_color_matrix=bt709:out_range=tv,format=yuv420p|yuv422p10le,setparams=...bt709`, plus stream
  tags, so players see proper BT.709 limited range.
- H.264 / H.265 (`hvc1` tag for Apple players), CRF 16, preset veryfast; ProRes 422 HQ (`prores_ks`
  profile 3). NTSC rates are passed as exact rationals (29.97 → 30000/1001).
- Written to `<name>.partial.<ext>`, renamed on success.

## 5. Robustness rules (learned the hard way)

- `ImageFile.LOAD_TRUNCATED_IMAGES = False`. A short read over a slow mount used to render as a half-grey
  frame. `_decode_rgb` reads the whole file into memory and retries 4 times with back-off.
- Analysis: undecodable frames are excluded and listed (`Analysis.failed`).
- Render: a frame that still can't be read is replaced by the previous frame and listed
  (`RenderResult.replaced`). The first frame failing aborts.
- Truncated JPEGs (no `FFD9` end marker) are flagged in the checks even when they decode.

## 6. Verification on real footage

Sequence: 379 frames, 9504 × 5346 (51 MP, Lightroom export, 16:9), sunset over a copper building
(2025-08-26), default settings.

| Metric | Value |
|---|---|
| Flicker (mean absolute frame-to-frame brightness jump), original | 1.18 levels |
| Flicker after correction, predicted | 0.054 |
| Flicker measured on the rendered 1080p H.264 video | 0.158 |
| Max deviation of any video frame from its prediction (after a constant −1.9 offset from the TV-range round trip) | 0.6 levels |

Synthetic checks (`tlstudio --self-test`, also run on every frozen release build): deviation from the
prediction at most 0.9 levels for H.264, 0.7 for H.265 and 0.09 for ProRes.

## 7. GUI notes

- Anchors are pyqtgraph `TargetItem`s: double-click the chart to add one, drag to move it, right-click to delete it.
- Testing: `QTest.mouseDClick` does **not** trigger pyqtgraph's double-click. Send raw `QMouseEvent`s
  (press, release, double-click, release), or call `MainWindow.add_anchor` directly as the tests do.
- Offscreen tests: `QT_QPA_PLATFORM=offscreen`. Patch `QMessageBox` static methods, because modal
  dialogs block forever without a display.
