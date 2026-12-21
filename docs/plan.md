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
   - Done (2026-12-12):
     - Import a folder or photos through the system file picker.
     - Lighten (star trails), comet trails (trails fade over a chosen number of frames) and mean.
     - Save as JPEG (4:4:4, quality 95, with the first photo's EXIF) or 16-bit TIFF (Deflate), in
       Pictures/NightStack.
     - Long jobs run in a foreground service with a wake lock and a live preview. They save a
       checkpoint every 30 s and offer to carry on after Android stops the app.
     - Checked on the S22 Ultra: 60 photos of 51 MP in 14 s, and the result is identical, pixel for
       pixel, to the same stack on the desktop.
   - Done (2026-12-15):
     - A video of the stack growing: one photo per frame, H.264 in an MP4 through the phone's
       hardware encoder (MediaCodec, not ffmpeg), 4K or HD at 24, 30 or 60 fps, ending on the
       finished picture for 2 s. The engine scales the full-resolution stack down for each frame
       (area average, BT.709 YUV 4:2:0), so trails stay as bright and thin as in the picture; a 4K
       frame takes 9 ms on the desktop. The muxer writes straight into Movies/NightStack. A video
       is made in one go, so a job with a video keeps no checkpoints and starts again if stopped.
     - Checked on the S22 Ultra (2026-12-18): 4K at 30 fps and HD at 60 fps both came out as
       designed (H.264 High, BT.709 limited range, 2 s on the finished picture), and the last frame
       matches the still (mean difference 1.7 levels of 255). 60 photos with a 4K video took 18.4 s
       with the app on screen; finishing the video took 1.3 s of that. The same checks passed on the
       OnePlus 15 (2026-12-21), whose encoder is Qualcomm's (mean difference 1.5 levels); there the
       stack with a 4K video took 8.3 s. Timings are under "Measured speeds".
     - Decoding is a pipeline: one decoder per core takes the next photo as soon as it is free, and
       photos are added in order as soon as they are ready, instead of in batches that wait for
       their slowest core. The memory for decoded photos is an eighth of the phone's RAM (512 MB
       to 2 GB); the 1 GB used before let only 6 photos of 51 MP decode at once. It has not been
       timed against the batches on the same phone: the S22 Ultra took 12.5 to 14 s with batches,
       and the OnePlus 15 never ran them.
   - Moved to v2: median. It needs every frame at once, so it is done strip by strip, like the
     sigma-clipped mean.
   - A locked phone is slower: Android then treats the app as a background service and, on the
     S22 Ultra, runs it on cores 0 to 6, without the fast X2 core (and probably at lower clocks).
     Lighten took 24 to 40 s locked, against 12.5 to 14 s on screen, and 61 s with a 4K video
     against 18 s. The wake lock is held, so the phone is not sleeping. The OnePlus 15 lets background work use all 8 cores, and a locked stack
     was only about 15% slower there (6.8 s against 5.7 to 6.0 s). Worth telling S22-class users to
     keep the app open.
   - Saving a TIFF is slow because of the gallery, not the copy: on the S22 Ultra copying the
     214 MB mean TIFF took 0.3 s, and making it visible in the gallery 15.4 s (Android reads the
     file then). Writing it straight into the gallery would not help. On the OnePlus 15 the same
     step took 0.2 s for a 116 MB TIFF, so the slow scan is the S22 Ultra's (or Samsung's). There,
     the result could be shown while the gallery finishes.
   - Possible speed-up: reuse decode buffers instead of allocating 150 MB per photo.
3. **v2: nightscapes from raw files.**
   - Star detection, triangle matching and a similarity or homography fit.
   - Warp the sky, then combine with a sigma-clipped mean; mean-stack the foreground.
   - A sky mask from a small on-device model, with a brush to fix it.
   - Save as 16-bit TIFF or DNG.
4. **Later:** shooting inside the app. Step 0 says it is worth it on the OnePlus 15 (30 s exposures
   through Camera2) but not on the S22 Ultra (0.1 s).

## Engineering rules

- **Memory:** a 61 MP frame is 366 MB as 16-bit RGB. Work in tiles or strips; keep aligned frames as
  16-bit files in the app's cache, not all in memory.
- **Heat:** plan for half to two-thirds of peak speed in long jobs. The heat test measures the real
  figure.
- **One engine:** algorithms live in `core/` with tests and no platform code. The app only moves files
  and shows results.

## Measured speeds

Step 0 timings with a Sony A7CR ARW (9728 x 6656) and a Lightroom JPEG (9504 x 5346), all on
2026-12-12:

- the development PC (24 threads);
- a OnePlus 15 (CPH2747, Snapdragon 8 Elite Gen 5, 6 cores at 3.6 GHz and 2 at 4.6 GHz, 16 GB,
  Android 17), the phone the app is aimed at;
- a Samsung Galaxy S22 Ultra (SM-S908B, Exynos 2200 from 2022, 8 cores, Android 16), an older phone.

The phones were cool, on a desk, plugged into a PC's USB port.

| Test | Desktop | OnePlus 15 | S22 Ultra |
|---|---|---|---|
| 61 MP alignment warp | 60 ms | 160 ms | 260 to 310 ms |
| 61 MP lighten blend | 15 ms | 11 ms | 17 ms |
| 20-frame sigma-clipped mean, 61 MP | 1.25 s | 6.6 s | 11.7 s |
| A7CR ARW decode (rawler) | 60 ms | 230 ms | 150 to 210 ms |
| Bilinear demosaic, 65 MP | 107 ms | 265 ms | 235 to 245 ms |
| A7CR ARWs, 4 decoded at once | 23.6 frames/s | 7.5 frames/s | 4.3 to 5.4 frames/s |
| 51 MP JPEG decode, one core (zune-jpeg) | 245 ms | 370 ms (Android: 340 ms) | 355 ms (Android: 325 ms) |
| Star trails from 51 MP JPEGs | 19 frames/s: 300 frames in 16 s | 12.8 frames/s: 300 in 23 s | 7.6 frames/s: 300 in 40 s |
| Star trails from the phone's own 12 MP JPEGs | | 55 frames/s | 38 frames/s |
| Storage write / read, 1 GB | 1325 / 2590 MB/s | 2065 / 2250 MB/s | 350 to 700 / 1700 MB/s |

The OnePlus 15 is about 1.7 times as fast as the S22 Ultra on work spread over all cores, but a
single decode on one core was no faster. Android may have run it on one of the slower cores; worth
checking before tuning single-frame work.

What the OnePlus 15 showed:

- **Camera2:** every camera allows RAW and manual control at the top support level ("level 3"),
  with exposures up to **30 s** and ISO up to 6400 (16000 on the telephoto). The 50 MP sensors are
  offered at 12.6 MP (4096 x 3072). Shooting inside the app is possible on this phone.
- **Heat:** in the 5-minute heat test each 61 MP warp went from 150 ms to 159 ms (6% slower),
  Android never reported any thermal status, and the battery warmed from 28.1 to 31.9 C. The S22
  Ultra lost a third of its speed in the same test.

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

### v1 in the app

60 JPEGs of 51 MP (9504 x 5346), stacked by the app from its `stack-input` folder with
`scripts/phone_stack.sh`; time from start to the picture saved in the gallery. The S22 Ultra stacked
60 different photos of one sequence (2026-12-12 with batches, 2026-12-18 with the pipeline); the
OnePlus 15 stacked 60 copies of one of them (2026-12-21, over a link too slow to copy 818 MB), which
costs the same to decode.

| Run | OnePlus 15 | S22 Ultra |
|---|---|---|
| Lighten, JPEG | 5.7 to 6.0 s (12 photos/s) | 12.5 to 14.1 s (batches) |
| Lighten with a 4K 30 fps video | 8.3 s | 18.4 s |
| Lighten with an HD 60 fps video | 6.8 s | |
| Comet trails (length 10) | 6.3 s | 13 to 14 s (batches) |
| Mean, 16-bit TIFF | 8.0 s (writing 2.1 s, gallery 0.2 s) | 28 to 35 s (gallery about 15 s) |
| Lighten, phone locked | 6.8 s | 24 to 40 s (61 s with a 4K video) |

The OnePlus 15 is two to three times as fast as the S22 Ultra here.

## Open questions

- Does the OnePlus 15's camera app save DNGs that rawler reads? The S22 Ultra's DNGs work.
- A release signing key: needed before the first release APK; the test app is debug-signed.
