# Stacking on an Android phone: is it feasible?

*2026-12-11, updated 2026-12-12. Status: being built as [Timestack](https://github.com/JingbiaoMei/Timestack) (called NightStack until 2026-12-22),
starting with the step 0 test app below. Phone and input are decided (see [Decisions](#decisions-2026-12-12)).*

## Question

The user would like a stacking tool on Android. Is a phone powerful enough, given how much compute
stacking needs?

## Short answer

**Yes for star trails and nightscape stacking; possible but not worth it for deep sky.** A recent
phone's CPU is not the blocker: the per-pixel work in stacking is simple, and phones already align and
merge long-exposure night frames on the device. The real constraints are **memory per app, thermal
throttling on long jobs, getting raw files onto the phone, and the code base**: Timelapse Studio is
Python + Qt, which does not ship well on Android. If Android matters, the stacking core should be a
native library (C++ or Rust) shared by the desktop tools and the phone app, decided **before** the
nightscape sister project is written.

This maps onto the three tiers in [the stacking strategy](2026-12-10-stacking-strategy.md):

| Tier | Job | Typical input | Main cost | Estimated time, recent flagship phone | Verdict |
|---|---|---|---|---|---|
| 1 | Star trails, comet trails, mean "long exposure" | 300 × 24–51 MP JPEG | JPEG decoding; the blend itself is a running max/mean | about 0.5–1 min | **Easy** |
| 1 | Median stack (remove people and cars) | 15–30 JPEG | Decoding, then a median in tiles | under 1 min | **Easy** |
| 2 | Nightscape: sky aligned on stars, ground still | 10–30 × 24–61 MP raw | Raw decode + demosaic (a few seconds per 61 MP frame); warp and sigma-clipped mean | about 1–3 min | **Feasible** |
| 3 | Deep sky (calibration, registration, drizzle, post-processing) | 100–500 frames + darks / flats / bias | Per-frame calibration and registration; tens of GB of data; a large processing UI | 10–30+ min, throttled | **Possible, not worth building**; keep using Siril |

The times are **estimates, not measurements**. They assume libjpeg-turbo / LibRaw class decoders on all
big cores of a 2025–26 flagship and NEON or GPU code for the per-pixel work. Mid-range phones are likely
2–4× slower. See [Measure before building](#measure-before-building) for how to replace them with
numbers from the user's own phone.

## Why the compute fits

- **Tier 1 is decode-bound.** A max or mean blend touches each byte once: a 51 MP RGB frame is 153 MB,
  which a phone's memory system handles in tens of milliseconds. Decoding the JPEG costs more, roughly
  0.1–0.2 s per 51 MP frame with all cores working, so 300 frames take about a minute. A running
  accumulator needs one frame of memory, whatever the frame count.
- **Tier 2 is raw-decode-bound.** Per frame:
  - raw decode + demosaic: a few seconds for 61 MP;
  - star detection on a downscaled image: under 0.1 s;
  - triangle matching + RANSAC: milliseconds;
  - warping the sky: well under a second on the CPU, faster on the GPU;
  - sigma-clipped integration: a few seconds for the whole 20-frame stack.

  Twenty 61 MP frames therefore take one to a few minutes. That is fine for a "process after the shoot"
  tool.
- **Phones already do this.** Pixel's Night Sight astrophotography mode captures up to 15 frames of up to
  16 s each, then aligns and merges them on the phone, and segments the sky with an on-device neural
  network. On iOS several apps stack on the device (SharpStacker, Eagle Image Stacker, AstroShader, Star
  Stacker, RoboTou Stacker). On Android, searches on 2026-12-11/12 found only Eagle Image Stacker
  (package `com.tssystems.librawtest`, paid). It was last updated in August 2022, has about 1,000
  installs, and a 2022 review found no stars in its stacked result. The gap looks real. Google Play
  itself could not be searched.

## The real constraints

1. **Memory.** One 61 MP frame is 732 MB as float32 RGB, and LibRaw's working buffer for it is about
   490 MB. Android kills apps that grow too large, so design for a working set of roughly 1–1.5 GB:
   - process in tiles or strips;
   - write aligned frames as 16-bit to the app's cache and read them back tile by tile;
   - never hold the whole stack in RAM.

   The desktop plan already requires this.
2. **Thermal throttling.** Phones slow down after a few minutes of all-core load. Budget about half to
   two-thirds of peak speed for multi-minute jobs. Moving warps and integration to the GPU (Vulkan
   compute) helps.
3. **Long jobs in the background.** A job that keeps running with the screen off needs a foreground
   service with a notification. Android 15 added a `mediaProcessing` foreground-service type for exactly
   this, limited to 6 hours per 24 hours. Checkpoint per frame so a killed job can resume.
4. **Getting files in.**
   - Sony ARW files reach the phone through a USB-C card reader, or the camera's transfer app where it
     supports raw.
   - The media index may not list ARW files, so use the system folder picker (Storage Access Framework),
     which reads any file type, but more slowly per file.
   - The phone's own camera (Camera2 RAW / DNG) is a separate input path. The longest exposure a
     third-party app may use varies by phone.
5. **Raw decoding.** LibRaw builds for Android (C++). It has the same ARW 6.0 lossy gap as on the
   desktop (see the raw-deflicker plan in `docs/ideas/`).
6. **Battery.** Not a real limit: about 2 minutes at about 10 W is about 0.3 Wh, under 2 % of a
   5000 mAh battery.
7. **Video.** For a star-trail video on the phone, use Android's hardware encoder (MediaCodec) rather
   than bundling a GPL ffmpeg build in an app store package.

## What it means for the code

Timelapse Studio's stack (Python, NumPy / SciPy, PySide6) is right for the desktop but a poor fit for a
phone app:

- Qt for Android exists for C++, but Python-Qt apps on Android are not a mature path;
- embedding Python (for example Chaquopy) works for NumPy code but adds size and complexity to every
  release.

The usual shape for this kind of app is a **Kotlin UI (Jetpack Compose) on top of a native core**:

| Core language | Building blocks | Desktop reuse | Notes |
|---|---|---|---|
| C++ | LibRaw, libjpeg-turbo, OpenCV (Apache-2.0, ships Android builds), Vulkan | Python bindings with pybind11 | Most ready-made parts; mature on Android |
| Rust | rawler (LGPL-2.1) or LibRaw via FFI, rayon, wgpu (Vulkan), image crates | Python bindings with PyO3; Kotlin bindings with UniFFI | Safer, good tooling; star detection, matching and stacking are small enough to write directly |

**Recommendation (pending the user's decision):** if an Android app is a real goal, write the
nightscape sister project's algorithmic core (stars, matching, warp, combine) as **one native library**
from the start. The desktop app calls it from Python and keeps its PySide6 GUI; the Android app calls it
from Kotlin. Writing the sister project in pure Python first and porting it later would mean writing it
twice. Timelapse Studio's tier 1 "Blend" mode can stay in NumPy: it is simple enough to reimplement on
the phone.

## Suggested scope for an Android app

1. **v1, tier 1:**
   - import a folder of JPEGs (from the camera or the phone);
   - star trails, comet trails, mean and median;
   - save JPEG or 16-bit TIFF, and a star-trail video through MediaCodec.

   This is cheap to compute and fast to build.
2. **v2, tier 2 from raw:**
   - star alignment;
   - a sky / ground mask (a small on-device segmentation model plus a brush to correct it);
   - sigma-clipped mean, saved as 16-bit TIFF / DNG.
3. **Maybe later:** a capture mode using the phone's own camera. Pixel's Night Sight already covers the
   basic case, so the distinctive feature is working with a real camera's raw files.
4. **Not:** deep sky. Siril remains the recommendation.

## Measure before building

To replace the estimates with numbers from the user's phone:

- **About 30 minutes, no app needed:** install Termux, `pkg install python python-numpy python-pillow`,
  and time a JPEG decode of one 51 MP frame and a running max over 20 frames.
- **1–2 days:** a minimal NDK benchmark app. It times:
  - LibRaw decode of a 61 MP ARW;
  - a 61 MP warp;
  - a 20-frame sigma-clipped mean, in tiles;
  - the same work repeated for 5 minutes, to see throttling.

## Decisions (2026-12-12)

| Question | Answer |
|---|---|
| Phone | **OnePlus 15**: Snapdragon 8 Elite Gen 5 (2 × 4.6 GHz + 6 × 3.62 GHz, Adreno 840), 12 or 16 GB LPDDR5X, UFS 4.1, Android 16 (OxygenOS 16), 7,300 mAh. Three 50 MP rear cameras (main, ultra-wide, 3.5× telephoto). |
| Input | **Both**: the Sony camera's files (ARW and JPEG, through a USB-C card reader) and the phone's own photos (JPEG, HEIF and DNG from its camera app). Capture inside the app comes later, if the phone allows it (below). |
| Offline | Yes (assumed, not asked). |
| Distribution | APKs on GitHub releases first, like Timelapse Studio; Google Play or F-Droid later. |

Still unknown, and found by step 0 on the phone itself:

- **How long an exposure the phone allows other apps.** Camera2 reports it per camera
  (`SENSOR_INFO_EXPOSURE_TIME_RANGE`). On Samsung phones the limit for other apps has been far below what
  the built-in camera does (about 0.1 s on one S22 Ultra camera), and nothing published covers the
  OnePlus 15. Capture inside the app is only worth building if it allows several seconds.
- Whether Camera2 delivers RAW from each of the three rear cameras.
- Real timings and throttling (below).

## Step 0: the test app

A small Android app that is also the start of the real project's structure:

- **Device report:** model, chip, cores, memory, Android version, thermal status.
- **Camera report:** for each camera and lens, RAW support, the exposure and ISO range, and the raw size.
- **Timings on the user's own files**, picked with the system file picker:
  - decode a Sony JPEG and ARW, and a phone JPEG/HEIF and DNG, with Android's decoder and the Rust one;
  - warp a 61 MP frame;
  - a running max over 20 frames (star trails);
  - a sigma-clipped mean over a stack of tiles;
  - storage write and read speed;
  - the same work repeated for 5 minutes, to see throttling.
- **Output:** a results screen and a JSON file shared from the phone, to replace the estimates in this
  document with measurements.
- **Build:** Kotlin + Jetpack Compose, with a Rust core built by `cargo-ndk`, 64-bit ARM only.
  Tools needed on this machine: a JDK, Gradle (through the project's wrapper), Rust with the Android
  target, and `cargo-ndk`. The Android SDK and NDK are already installed.

## Sources

- [GSMArena: OnePlus 15 specifications](https://www.gsmarena.com/oneplus_15_5g-14206.php)
- [Notebookcheck: OnePlus 15 announcement (battery)](https://www.notebookcheck.net/OnePlus-15-now-official-with-Qualcomm-Snapdragon-8-Elite-Gen-5-and-massive-silicon-carbon-battery.1147850.0.html)
- [Samsung developer forum: Camera2 long exposure limits](https://forum.developer.samsung.com/t/camera-long-exposure-time/3227)
- [Eagle Image Stacker for Android on APKCombo](https://apkcombo.com/eagle-image-stacker/com.tssystems.librawtest/)

- [Google Research: Astrophotography with Night Sight on Pixel phones](https://research.google/blog/astrophotography-with-night-sight-on-pixel-phones/)
- iOS stacking apps found on 2026-12-11:
  - [SharpStacker](https://apps.apple.com/us/app/sharpstacker/id6783673108)
  - [Eagle Image Stacker](https://apps.apple.com/app/id6757908614)
  - [AstroShader](https://apps.apple.com/us/app/astroshader/id6444631986)
  - [Star Stacker](https://apps.apple.com/us/app/star-stacker/id1549693927)
  - [RoboTou Stacker](https://apps.apple.com/app/id6761755082)
- The memory figures are computed from frame sizes. The time estimates are reasoned, not measured.
