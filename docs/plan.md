# NightStack plan

*Started 2026-12-12. The feasibility analysis this builds on is in Timelapse Studio:
[Stacking on an Android phone: is it feasible?](https://github.com/JingbiaoMei/TimelapseStudio/blob/main/docs/analysis/2026-12-11-android-stacking-feasibility.md)
and the [stacking strategy](https://github.com/JingbiaoMei/TimelapseStudio/blob/main/docs/analysis/2026-12-10-stacking-strategy.md).*

## Decisions

| Question | Decision |
|---|---|
| First phone | OnePlus 15: Snapdragon 8 Elite Gen 5 (8 cores, up to 4.6 GHz), 12 or 16 GB, Android 16 |
| Input | Both: a Sony camera's files (ARW and JPEG, through a USB-C card reader) and the phone's own photos (JPEG, HEIF, DNG) |
| Engine | Rust (`core/`), shared with future desktop tools; the Android app calls it through JNI (`android/native/`) |
| App | Kotlin + Jetpack Compose, 64-bit ARM only, Android 12 (API 31) or newer |
| Raw decoding | [rawler](https://github.com/dnglab/dnglab) (LGPL-2.1, pure Rust). It reads every Sony ARW compression, including the lossy wavelet "ARW 6.0" that LibRaw does not read yet, and phone DNGs. It decodes the Sony A7CR's ARW (checked 2026-12-12) |
| JPEG decoding | zune-jpeg in the engine; Android's own decoder is measured alongside it |
| Distribution | APKs on GitHub releases first; Google Play or F-Droid later |
| Offline | Yes. Nothing leaves the phone unless the user shares it |
| Deep sky | Not planned: Siril does it |

## Steps

1. **Step 0: test app** (this repository now). It replaces the estimates in the feasibility analysis
   with measurements from the phone, and finds out what Camera2 allows on each camera.
   - It answers two questions. Is shooting inside the app worthwhile? That depends on the longest
     exposure other apps may use. And how long will a real stack take?
2. **v1: star trails from JPEGs.**
   - Import a folder through the system file picker.
   - Lighten (star trails), comet trails, mean, median.
   - Save as JPEG or 16-bit TIFF, plus a star-trail video through the phone's hardware encoder
     (MediaCodec, not ffmpeg).
   - Long jobs run in a foreground service and checkpoint every frame.
3. **v2: nightscapes from raw files.**
   - Star detection, triangle matching and a similarity or homography fit.
   - Warp the sky, then combine with a sigma-clipped mean; mean-stack the foreground.
   - A sky mask from a small on-device model, with a brush to fix it.
   - Save as 16-bit TIFF or DNG.
4. **Later, if step 0 says so:** shooting inside the app.

## Engineering rules

- **Memory:** a 61 MP frame is 366 MB as 16-bit RGB. Work in tiles or strips; keep aligned frames as
  16-bit files in the app's cache, not all in memory.
- **Heat:** plan for half to two-thirds of peak speed in long jobs. The heat test measures the real
  figure.
- **One engine:** algorithms live in `core/` with tests and no platform code. The app only moves files
  and shows results.

## Desktop baseline

The step 0 timings on the development PC (24 threads, 2026-12-12), using a Sony A7CR ARW and a
Lightroom JPEG (9504 x 5346), for comparison with the phone:

| Test | Desktop |
|---|---|
| 61 MP alignment warp | 60 ms |
| 61 MP lighten blend | 15 ms |
| 20-frame sigma-clipped mean, 61 MP | 1.25 s |
| A7CR ARW decode (rawler) | 60 ms |
| Bilinear demosaic, 65 MP | 107 ms |
| 51 MP JPEG decode, one core (zune-jpeg) | 245 ms |
| Star trails from 51 MP JPEGs | 19 frames/s, so 300 frames in about 16 s |

## Open questions

- What does Camera2 report for the OnePlus 15's three rear cameras (RAW, longest exposure)? Step 0
  shows it.
- Does the phone's camera app save DNGs that rawler reads? Step 0 tries.
- A release signing key: needed before the first release APK; the test app is debug-signed.
