# Stacking: what to build, and where

*Analysis 2026-12-10. **Decision (agreed 2026-12-10):** tier 1 goes into Timelapse Studio after v0.1;
tier 2 becomes a sister project; tier 3 is not built (use Siril). Also intended as input for the planned
all-in-one photo studio.*

## Question

Should Timelapse Studio include image stacking (several algorithms), plus alignment for landscape and for
star / galaxy / deep-sky shooting, or should that be a sister package?

## Answer in one paragraph

Split stacking by what it needs, not by what it is called. Blending a tripod sequence (star trails, motion
blur, median people removal) reuses almost all of Timelapse Studio and needs no new dependencies, so it
belongs inside it. Nightscape stacking (stars aligned, ground frozen) needs raw decoding, star
registration, distortion-aware warping and masks. It is a different data model with different
dependencies and UI, and it is a real gap in open-source tools, so it should be a sister project. Deep-sky
processing is already done very well by free, open-source Siril 1.4, so it is not worth rebuilding.

## The three tiers

| Tier | Features | Needs | Where | Effort |
|---|---|---|---|---|
| **1. Sequence blending** | Star trails (lighten / max), comet trails (fading tails), gap filling between frames; a star-trail *video* that builds up over time; motion-blur video (rolling mean); median stack to remove people and cars; mean stack as a simulated long exposure | Same input folder, tripod (no alignment), 8/16-bit frames, numpy only | **Timelapse Studio**, "Blend" mode | Small: a new per-frame operator in the render loop, plus a still-image writer |
| **2. Nightscape stacking** | Sky aligned on stars while the ground stays still, for noise reduction; separate sky and ground stacks blended with a mask; rejection of planes and satellites; optional tracked-sky + untracked-ground blending | Raw decoding (linear data), star detection, star matching, warping that handles lens distortion and field rotation, sky/ground mask, float32 processing in tiles | **Sister project** | Large |
| **3. Deep sky** | Bias / dark / flat calibration, debayering, drizzle, background extraction, photometric colour calibration, tracked-mount data | Years of work | **Don't build**: use Siril, optionally driven from scripts | n/a |

### Why tier 1 belongs in Timelapse Studio

- Same input (a folder of exported frames), same decode / cache / preview / checks code, same ffmpeg
  output. Only the per-frame operation changes.
- Lighten, darken and mean are running accumulators, so memory stays flat even for 51 MP × 1000 frames.
  Median needs the whole stack per pixel. Do it in horizontal strips (read each frame's strip, take the
  median, write the strip), which keeps RAM under about 1–2 GB.
- The users are the same: someone shooting a night timelapse wants the star-trail still and video from
  the same folder.
- Optional extra: **timelapse stabilisation** (tripod drift, wind, thermal creep). Feature-based global
  alignment (ORB/AKAZE + RANSAC similarity) plus trajectory smoothing. This adds OpenCV (~60–100 MB);
  translation-only phase correlation with numpy FFT is a lighter first step.

### Why tier 2 should be a sister project

- **Different data model.** Full-resolution linear float images and per-pixel statistics, not a 1D
  brightness curve with 8-bit LUTs.
- **Different dependencies.** `rawpy` (LibRaw) for Sony ARW and other raws, OpenCV for warping and features,
  `tifffile` for 16/32-bit output, possibly `astropy` for FITS. These would roughly double the timelapse
  download for people who only want deflicker.
- **Different UI.** Mask painting / refinement, an alignment quality view (residuals, star-match counts),
  per-frame rejection statistics.
- **A real gap.** Sequator (the reference tool for sky/ground stacking) is free but closed-source and
  Windows-only. Starry Landscape Stacker is a paid Mac app. A pixls.us thread asking for an open-source
  sky-stacking and foreground tool ended without one. Siril and DeepSkyStacker are open source, but they
  target deep sky and have no "freeze ground" mode.

### Why not tier 3

Siril 1.4 (stable December 2025, 1.4.3 in May 2026) is free, open source (GPL) and cross-platform. It
already does calibration, star registration, astrometric registration with distortion correction (up to
5th-order polynomials, SIP convention), drizzle, photometric colour calibration, and Python scripting
(`sirilpy`). Rebuilding that adds little. If the photo studio needs deep sky, it should **drive Siril**
(generate a `.ssf` script or call `siril-cli`) instead of reimplementing it.

## Algorithm catalogue (for the sister project and the photo studio)

### Alignment

| Scene | Method | Notes |
|---|---|---|
| Tripod timelapse / landscape drift | Phase correlation (translation); ECC (`cv2.findTransformECC`, affine/homography) | Fast, sub-pixel; ECC needs a reasonable initial guess |
| Handheld bursts, larger motion | ORB / AKAZE / SIFT features + RANSAC homography | SIFT is patent-free since 2020 and in OpenCV main |
| Stars, untracked wide field | Detect stars (local-maximum + threshold on a background-subtracted image, centroid or Gaussian fit) → match by triangle invariants (the astroalign approach) → RANSAC similarity/affine → **local refinement** | One homography cannot follow field rotation through a wide-angle lens. Refine with a polynomial (SIP-like, 2nd–3rd order) or a thin-plate spline / grid of local homographies |
| Stars, tracked mount | Same matching, similarity transform is usually enough | |
| Planetary / lunar | Multi-point "lucky imaging" alignment | Out of scope (PlanetarySystemStacker, AutoStakkert exist) |

### Combining (per pixel, over N aligned frames)

| Method | Use |
|---|---|
| Mean | Noise reduction (√N), simulated long exposure |
| Median | Removes moving objects; noisier than mean (≈1.25× sigma) |
| Max / lighten, min / darken | Star trails; dark-frame-like minimum |
| Comet / fading max | Star trails with tapering tails: `acc = max(acc * decay, frame)` |
| Kappa-sigma clipped mean | Removes planes / satellites / hot pixels |
| Winsorized sigma clipping | Better behaved than plain clipping for N ≈ 10–30 |
| Linear-fit clipping | Handles gradients that change (moonrise, light pollution) |
| Percentile clipping | Small N (< 8) |
| Weighted mean | Weights from noise, star FWHM, star count or background level; drop the worst frames |

### Engineering constraints

- 51 MP × 3 channels × float32 = **612 MB per frame**. Rejection methods need all N frames per pixel, so
  process in strips / tiles with memory-mapped intermediates, never whole stacks in RAM.
- Work in **linear** light (raw → demosaic → linear). JPEG exports are gamma-encoded, noise-reduced and
  8-bit, so they are acceptable for tier 1 and poor input for tier 2.
- Output 16-bit TIFF (or 32-bit float TIFF / FITS) for editing afterwards.

## Suggested structure of the sister project

```
nightscape-stacker/            working name ("SkyStack"); PyPI names checked free 2026-12-10:
  stacker/io_raw.py            rawpy decode, white balance, linear output, EXIF
  stacker/stars.py             detection, centroids, triangle matching, RANSAC
  stacker/warp.py              similarity / homography / polynomial / TPS warps, tiled remap
  stacker/mask.py              sky/ground segmentation (gradient + brightness seed, then the user refines)
  stacker/combine.py           tiled mean / median / sigma / winsorized / linear-fit / weighted
  stacker/gui.py               PySide6, reusing Timelapse Studio's patterns
```

**Sharing code with Timelapse Studio:** copy the ~200 lines of shared I/O (robust decode with retries,
folder scan, checks, thread-pool pipeline) at first. Extract a shared core library only when both apps
exist and the overlap is clear. The photo studio may become that shared home.

**If an Android app is wanted (added 2026-12-11, not decided):** write the algorithmic core (stars,
matching, warp, combine) as one native library (C++ or Rust) with Python bindings for this desktop app
and Kotlin bindings for the phone, instead of the pure-Python modules above. See
[Android stacking feasibility](2026-12-11-android-stacking-feasibility.md).

## Roadmap sketch

1. Timelapse Studio v0.1 release (published on GitHub 2026-12-11).
2. Timelapse Studio "Blend" mode (tier 1): star trails + comet + gap fill, star-trail video, rolling-mean
   video, median still. Then optional stabilisation.
3. Sister project MVP: raw input → star registration (similarity) → sky mean / sigma stack → ground
   mean stack → mask blend → 16-bit TIFF.
4. Then distortion-aware warps, rejection methods, quality weighting, GUI mask editing.

## Sources

- Sequator alternatives and description: https://alternativeto.net/software/sequator
- pixls.us, "Open source tool for sky stacking and foreground extraction":
  https://discuss.pixls.us/t/open-source-tool-for-sky-stacking-and-foreground-extraction/17204
- Siril 1.4.0 release notes: https://siril.org/download/2025-12-05-siril-1-4-0/
- Siril 1.4.3: https://siril.org/download/2026-05-06-siril-1-4-3/
- Siril registration documentation: https://siril.readthedocs.io/en/latest/preprocessing/registration.html
