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

## Measured speeds

Step 0 timings with a Sony A7CR ARW (9728 x 6656) and a Lightroom JPEG (9504 x 5346), on the
development PC (24 threads) and on a Samsung Galaxy S22 Ultra (SM-S908B, Exynos 2200, 8 cores,
Android 16), both 2026-12-12. The phone was cool, on a desk, charging from a PC's USB port.

| Test | Desktop | S22 Ultra |
|---|---|---|
| 61 MP alignment warp | 60 ms | 260 to 310 ms |
| 61 MP lighten blend | 15 ms | 17 ms |
| 20-frame sigma-clipped mean, 61 MP | 1.25 s | 11.7 s |
| A7CR ARW decode (rawler) | 60 ms | 150 to 210 ms |
| Bilinear demosaic, 65 MP | 107 ms | 235 to 245 ms |
| A7CR ARWs, 4 decoded at once | 23.6 frames/s | 4.3 to 5.4 frames/s |
| 51 MP JPEG decode, one core (zune-jpeg) | 245 ms | 355 ms (Android's own decoder: 325 ms) |
| Star trails from 51 MP JPEGs | 19 frames/s, so 300 frames in about 16 s | 7.6 frames/s, so 300 frames in about 40 s |
| Star trails from the phone's 12 MP JPEGs | | 38 frames/s |
| Storage write / read, 1 GB | 1325 / 2590 MB/s | 350 to 700 / 1700 MB/s |

What the S22 Ultra showed:

- **Raw files need the engine.** Android's decoder only reads the 1616 x 1080 preview inside an ARW.
  The phone's own DNGs (Expert RAW / Pro mode) are "LinearRaw", stored already demosaiced, and rawler
  reads them (10 MP telephoto DNG: 250 ms).
- **Heat:** a 61 MP warp in a loop for 5 minutes. Android reported "light" thermal status after
  2 minutes and "moderate" after 3; after 4 minutes each warp took 1.5 times as long (about
  two-thirds of the starting speed). This matches the planning figure below.
- **Camera2:** every camera allows RAW and manual control, but the longest exposure is **0.1 s** and
  the highest ISO 3200. The 108 MP main camera is only offered at 12 MP (4000 x 3000). Samsung's own
  camera app goes far longer, but other apps cannot. On this phone, shooting inside the app would be
  far worse than importing.

## Open questions

- What does Camera2 report for the OnePlus 15's three rear cameras (RAW, longest exposure)? Step 0
  shows it. On the S22 Ultra the limit is 0.1 s.
- Does the OnePlus 15's camera app save DNGs that rawler reads? The S22 Ultra's DNGs work.
- A release signing key: needed before the first release APK; the test app is debug-signed.
