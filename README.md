# Timestack

(Called NightStack until 2026-12-22.)

Photo stacking and time lapses on an Android phone, made for the night: trails of stars or lights,
averages that cut noise and smooth water and clouds, scenes without the people walking through
them, time lapses, and next, nightscapes from raw files. From your camera's files or the phone's own photos.

**Status: v1 done, v2 started.** The app stacks a sequence of JPEGs into **trails** (of stars,
car lights or planes), **comet trails**, an **average**, a picture **without passers-by** or the
**darkest** value of each pixel, saved as a JPEG or a 16-bit TIFF in
Pictures/Timestack, or makes a **time lapse** video of them in Movies/Timestack, or both at once. It also keeps
the step 0 **phone test**, which measures what a phone can do; results from a OnePlus 15 and a Galaxy
S22 Ultra are in [docs/plan.md](docs/plan.md#measured-speeds). The engine for v2 (nightscapes from
raw files) runs on a desktop so far.

## Install

Timestack runs on 64-bit ARM phones with Android 12 or newer.

1. On the phone, download `timestack-….apk` from the
   [latest release](https://github.com/JingbiaoMei/Timestack/releases/latest).
2. Open it, and allow installing from that source when Android asks.

To update, install a newer release the same way; everything already made is kept. The app has no
internet access, so it cannot tell you about a new version. What changed is in
[CHANGELOG.md](CHANGELOG.md).

## What is planned

1. **Step 0 (done): the phone test.** It times the hard parts on your phone and reports what the
   cameras allow.
2. **v1 (done): stacking JPEGs.** Trails, comet trails, an average, without passers-by and darkest
   from a folder of JPEGs, saved as a JPEG or 16-bit TIFF, and time lapses: plain, with comet
   trails, or with the trails, average or darkest building up, alone or beside the picture, in ten
   languages. Tested on
   a OnePlus 15 and a Galaxy S22 Ultra.
3. **v2 (now): nightscapes from raw files.** The sky is aligned on the stars and the foreground is
   kept sharp, using a sky mask. The result is a 16-bit TIFF or DNG. The engine (star finding,
   matching, stacking in strips) runs on a desktop; the app and the sky mask come next.
4. **Later:** shooting inside the app, on phones that allow long exposures (the OnePlus 15 allows
   30 s; the S22 Ultra only 0.1 s).

Deep-sky astrophotography is not planned; [Siril](https://siril.org) does it well.

The reasoning behind the plan is in [docs/plan.md](docs/plan.md).

## Stacks and time lapses

1. Shoot a sequence from a tripod, one photo after another: for star trails, many exposures of 10 to
   30 s; for traffic trails or silky water, a few seconds each. Copy the JPEGs to the phone (from a
   Sony camera, through a USB-C card reader), or use the phone's own photos.
2. Tap **Stack** for one picture, **Time lapse** for a video, or **Stack and time lapse** for a
   picture and a video from the same photos. Each takes three steps:
   1. **Photos:** choose **A folder** (every JPEG in it, in name order) or **Some photos**. The photos
      show as small pictures; tap one to leave it out, for example one spoiled by a torch.
   2. For a stack (or both), what to make: **Trails** (the brightest value of each pixel), **Comet
      trails** (trails that fade, over a chosen number of photos), **Average**, **Without
      passers-by** (what most of the photos show at each pixel, so people and cars passing through
      disappear; up to 256 photos) or **Darkest** (the darkest value of each pixel, so passing
      lights disappear). For a time lapse, the style: **Plain** (each photo as it is), **Comet
      trails** (moving lights drag a fading tail), **Trails building up** (the trails draw
      themselves, and the video ends on the finished picture for 2 s), **Average building up**
      or **Darkest building up**.
   3. For a stack, **JPEG** or **16-bit TIFF**. For a time lapse, 4K or HD at 24, 30 or 60 frames a
      second, one photo per frame. For both, the picture's format, and a video that is a **plain
      time lapse** or shows the stack building up (the trails, comet trails, average or darkest;
      without passers-by is only known once every photo is in, so its video is always plain).

   The choices are remembered for next time.
3. Tap **Stack**, **Make the time lapse** or **Make both**. The result fills the screen as it
   grows; pinch to zoom in on it. It carries on with the screen off or in another app, with its progress in a
   notification. If Android stops the app, the home screen offers to carry on from the last
   checkpoint; anything with a video starts again, because a video is made in one go.
4. The result opens full screen: pinch or double-tap to zoom, tap to hide the controls. For a
   picture, **Open** shows it in another app and **Share** sends it; for a time lapse, **Play** and
   **Share** do the same with the video; with both, **Video** plays the video. The bin deletes it
   from the phone (Android asks first). The home screen lists everything made, newest first.

The app follows the phone's light or dark theme; **Settings → Appearance** can keep it light or dark.
Pictures are always shown on black.

The app speaks English, Simplified and Traditional Chinese, Japanese, Korean, Spanish, Portuguese,
French, German and Russian, following the phone's language. On Android 13 and later, **Settings →
Language → Change** picks another for Timestack alone. The phone test stays in English, and so do
messages from the engine itself (for example why a photo was skipped). The words are in
`android/app/src/main/res/values*/strings.xml`; the English file has notes for translators, and
`scripts/check_strings.py` checks every translation against it.

The picture is saved in **Pictures/Timestack**, named after the first photo and the kind
(`DSC06943_trails_300.jpg`, or `_comet_`, `_average_`, `_clean_` without passers-by, `_darkest_`).
A JPEG keeps the first photo's camera, lens, settings, time and place. A video is saved in
**Movies/Timestack** in the same way (`DSC06943_timelapse_300.mp4` for a plain time lapse, or
`_comet_`, `_trails_`, `_average_` or `_darkest_` for one of the stack).

Without passers-by needs every photo at once: while the photos are read, the app keeps each one,
uncompressed, in its own folder (a 50 MP photo takes 150 MB; it checks there is room first) and shows
their average. Then it compares them all, a strip of the picture at a time ("Comparing the photos"),
and deletes what it kept. On a OnePlus 15, 24 photos of 38 MP took 12 s, 8 s of it comparing.

A photo that cannot be read, or has a different size from the first, is skipped and listed. On a
OnePlus 15, 60 photos of 51 MP stack in about 6 s (8 s with a 4K video), and in 7 s with the phone
locked. On a Galaxy S22 Ultra they take about 14 s (18 s with a 4K video) with the app on screen;
locked, the same stack took 24 to 40 s, because Android then keeps the app off its fastest core.

The video keeps the photos' shape up to 16:9 (wider photos are cropped to 16:9), 2160 pixels high
for 4K or 1080 for HD, and is never larger than the photos. It is H.264 in an MP4, made by the phone's
own video encoder at about 50 Mbit/s for 4K at 30 fps. If the phone cannot encode 4K at the chosen
frame rate, the video is HD and the result says so.

## The phone test

The phone test (**Settings → Phone test**) shows the phone's chip, memory and Android version, and
what each camera lets other apps do: RAW support, the longest exposure and the ISO range. Then it
measures:

| Test | What it does |
|---|---|
| Compute | A 61 MP alignment warp, a lighten blend, and a 20-frame sigma-clipped mean, on synthetic frames |
| Storage | Writes 1 GB to the app's cache, flushes it, and reads it back |
| Your files | Decodes each file you add with the Rust engine and with Android's own decoder. For JPEGs it also times a star-trail run; for raw files a demosaic and 4 decodes at once |
| Heat test | 5 minutes of continuous work, noting speed, thermal status and battery temperature every 10 s |

Nothing leaves the phone unless you tap **Share results**, which sends the report (JSON text) to an app
you choose. The report is also saved in the app's folder.

### Run it from a computer (adb)

With the phone connected over USB or wireless debugging, and unlocked:

```bash
scripts/build_android.sh
scripts/phone_test.sh [--heat 300] DSC00001.ARW DSC00001.JPG phone.dng
scripts/phone_stack.sh [--mode lighten|comet|mean|median|darken|latest] [--format jpeg|tiff] [--video 4k|hd] [--plain] [--time-lapse] DSC*.jpg
```

`phone_test.sh` installs the APK and copies the files into the app's folder
(`/sdcard/Android/data/io.github.jingbiaomei.timestack/files/test-files/`; the app adds files found
there). It then starts the run and shows its progress. The results are saved in `output/phone/`. If
the phone disconnects, the run carries on in the app: reconnect and run `phone_test.sh --fetch`.

`phone_stack.sh` copies the JPEGs into the app's `stack-input` folder, stacks them on the phone and
copies the results (picture and video) to `output/phone/`. `--video` adds a video of the stack
building up, as the app's Stack and time lapse does, or with `--plain`, a plain time lapse.
`--time-lapse` makes only the video, as the app's Time lapse does (`--mode latest` for a plain one).
It follows the job through `last-job.log` in the app's folder, as some phones drop the app's log
lines. In a debug build, `adb shell am start -n io.github.jingbiaomei.timestack/.MainActivity --es
run new --es make both` (or `stack`, `timelapse`) opens that screen with the JPEGs in `stack-input`
chosen, to try the screens without the system's file picker. Without files, it stacks the JPEGs
already in `stack-input` again. Over a slow connection, `--no-install` and `--no-pull` skip installing the APK
and copying the results back.

To pair a phone for wireless debugging, turn on **Developer options → Wireless debugging** and tap
**Pair device with pairing code**. Then run `adb pair IP:PORT` with the address and code shown, and
`adb connect IP:PORT` with the address on the Wireless debugging screen. This also works through a
VPN such as Tailscale, with the phone's VPN address and the ports shown on the phone. A phone already
allowed over USB still needs pairing once.

### Use

In **Settings → Phone test**:

1. Copy test files to the phone. For example, a Sony JPEG and ARW through a USB-C card reader, plus a
   photo and a RAW (DNG) from the phone's camera.
2. Tap **Add files**, pick them, then **Run tests**. It takes a few minutes; keep the app open.
3. Optionally tap **Heat test (5 min)**.
4. Tap **Share results**.

## Build

Needs Linux or macOS (on Windows, use WSL), with:

- Rust with the Android target and `cargo-ndk`:
  `rustup target add aarch64-linux-android && cargo install --locked cargo-ndk`;
- the Android SDK with NDK 28.2.13676358 (`ANDROID_HOME`, default `~/Android/Sdk`);
- JDK 17 or newer (`JAVA_HOME`).

```bash
scripts/test.sh                  # engine tests on this computer
scripts/stack_desktop.sh FILE…   # stack JPEGs on this computer with the same engine (output/stack.jpg;
                                 # --video FILE.y4m for the video frames)
scripts/nightscape_desktop.sh RAW…  # v2: stack a nightscape from raw files on this computer
                                 # (output/nightscape/: sky.tif, ground.tif; --mask FILE.jpg joins them)
scripts/bench_desktop.sh FILE…   # the phone test's timings on this computer, for comparison
scripts/build_android.sh         # APK in android/app/build/outputs/apk/debug/
scripts/phone_test.sh FILE…      # install and run the phone test on a connected phone (adb)
scripts/phone_stack.sh FILE…     # stack JPEGs on a connected phone (adb)
scripts/check_strings.py         # check the translations against the English words
scripts/licenses.py              # after changing a library: list the licences shown in the app
```

Gradle builds the Rust engine itself (task `cargoNdkBuild`), always optimised. CI also builds a debug
APK on every push (under **Actions**, as an artifact). A debug APK is signed with another key than a
release, so Android installs one over the other only after the first is uninstalled, which clears the
app's list (the pictures and videos stay in the gallery).

### Release

1. Set `versionName` in `android/app/build.gradle.kts`, add 1 to `versionCode`, set the same version in
   `Cargo.toml`, and describe the changes in `CHANGELOG.md`.
2. Run `scripts/build_android.sh release`. It shrinks and signs the APK, and copies it to
   `output/release/`.
3. Try it on a phone (`APK=output/release/timestack-….apk scripts/phone_stack.sh FILE…`), then tag the
   commit and attach the APK to a GitHub release.

Releases are signed on the maintainer's computer with a key that is never committed: a keystore, and
a properties file naming it (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`), in `.api_keys/`
or wherever `TIMESTACK_SIGNING` points. Android only updates an app to a version signed with the same
key, so keep a backup of both files. Without them, a release build is left unsigned.

## Layout

| Folder | What |
|---|---|
| `core/` | The engine, in Rust: decoding and raw development, stacking, JPEG and TIFF output, video frames; for nightscapes, finding and matching stars, warping and stacking in strips. No platform code, so desktop tools can use it too |
| `android/native/` | The bridge from Kotlin to the engine (JNI) |
| `android/app/` | The Android app (Kotlin, Jetpack Compose) |
| `scripts/` | Build, test and benchmark scripts |
| `docs/` | Plan and decisions |

## Related

[Timelapse Studio](https://github.com/JingbiaoMei/TimelapseStudio) deflickers and renders timelapse
videos on the desktop. Its docs hold the stacking analysis this project starts from.

## License

MIT; see [LICENSE](LICENSE). The licences of everything inside the app are in the app, under
**Settings → Open source licences**. The main libraries used by the engine:

| Library | License |
|---|---|
| [rawler](https://github.com/dnglab/dnglab) (raw decoding) | LGPL-2.1 |
| [zune-jpeg](https://github.com/etemesi254/zune-image) | MIT / Apache-2.0 / Zlib |
| [jpeg-encoder](https://github.com/vstroebel/jpeg-encoder) | MIT / Apache-2.0, and the IJG license |
| [tiff](https://github.com/image-rs/image-tiff), with flate2 and miniz_oxide for compression | MIT; MIT / Apache-2.0; MIT / Apache-2.0 / Zlib |
| [rayon](https://github.com/rayon-rs/rayon), [serde_json](https://github.com/serde-rs/json), [jni-sys](https://github.com/jni-rs/jni-sys), [libc](https://github.com/rust-lang/libc) | MIT / Apache-2.0 |

This software is based in part on the work of the Independent JPEG Group (through jpeg-encoder).

The app uses AndroidX libraries and icons from [Material Symbols](https://fonts.google.com/icons)
(both Apache-2.0). rawler is linked into the app's native library. Its
LGPL-2.1 terms are met because this project's complete source is public, so anyone can rebuild the
app with a changed rawler.
