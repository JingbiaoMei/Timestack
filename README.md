# NightStack

Star-trail and nightscape stacking on an Android phone, from your camera's files and the phone's own
photos.

**Status: v1 in progress.** The app stacks a sequence of JPEGs into **star trails**, **comet
trails** or a **mean**, and saves a JPEG or a 16-bit TIFF in Pictures/NightStack. It also keeps the
step 0 **phone test**, which measures what a phone can do; results from a OnePlus 15 and a Galaxy
S22 Ultra are in [docs/plan.md](docs/plan.md#measured-speeds).

## What is planned

1. **Step 0 (done): the phone test.** It times the hard parts on your phone and reports what the
   cameras allow.
2. **v1 (now): star trails from JPEGs.** Star trails, comet trails and mean from a folder of JPEGs,
   saved as a JPEG or 16-bit TIFF (done). Next: a star-trail video.
3. **v2: nightscapes from raw files.** The sky is aligned on the stars and the foreground is kept
   sharp, using a sky mask. The result is a 16-bit TIFF or DNG.
4. **Later:** shooting inside the app, on phones that allow long exposures (the OnePlus 15 allows
   30 s; the S22 Ultra only 0.1 s).

Deep-sky astrophotography is not planned; [Siril](https://siril.org) does it well.

The reasoning behind the plan is in [docs/plan.md](docs/plan.md).

## Stacking photos

1. Shoot a sequence from a tripod: for star trails, many exposures of 10 to 30 s one after another.
   Copy the JPEGs to the phone (from a Sony camera, through a USB-C card reader), or use the phone's
   own photos.
2. On the **Stack** tab, tap **Choose a folder** (every JPEG in it, in name order) or **Choose
   photos**.
3. Pick **Star trails**, **Comet trails** (with how many photos the trails take to fade) or **Mean**,
   and **JPEG** or **16-bit TIFF**.
4. Tap **Stack**. A preview shows the stack building up. Stacking carries on with the screen off or in
   another app, with its progress in a notification; if Android stops the app, it offers to carry on
   from the last checkpoint.
5. The result is saved in **Pictures/NightStack**, named after the first photo (for example
   `DSC06943_startrails_300.jpg`). A JPEG keeps the first photo's camera, lens, settings, time and
   place.

A photo that cannot be read, or has a different size from the first, is skipped and listed. On a
Galaxy S22 Ultra, 60 photos of 51 MP stack in about 14 s.

## The phone test

The **Phone test** tab shows the phone's chip, memory and Android version, and what each camera lets other apps do: RAW
support, the longest exposure and the ISO range. Then it measures:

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
scripts/phone_stack.sh [--mode lighten|comet|mean] [--format jpeg|tiff] DSC*.jpg
```

`phone_test.sh` installs the APK and copies the files into the app's folder
(`/sdcard/Android/data/io.github.jingbiaomei.nightstack/files/test-files/`; the app adds files found
there). It then starts the run and shows its progress. The results are saved in `output/phone/`. If
the phone disconnects, the run carries on in the app: reconnect and run `phone_test.sh --fetch`.

`phone_stack.sh` copies the JPEGs into the app's `stack-input` folder, stacks them on the phone and
copies the result to `output/phone/`.

To pair a phone for wireless debugging, turn on **Developer options → Wireless debugging** and tap
**Pair device with pairing code**. Then run `adb pair IP:PORT` with the address and code shown, and
`adb connect IP:PORT` with the address on the Wireless debugging screen.

### Install

The app is built for 64-bit ARM phones with Android 12 or newer.

1. Get the APK. CI builds it on every push (under **Actions**, as an artifact); you can also build it
   yourself (below).
2. Open it on the phone and allow installing from that source when Android asks.

### Use

On the **Phone test** tab:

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
scripts/stack_desktop.sh FILE…   # stack JPEGs on this computer with the same engine (output/stack.jpg)
scripts/bench_desktop.sh FILE…   # the phone test's timings on this computer, for comparison
scripts/build_android.sh         # APK in android/app/build/outputs/apk/debug/
scripts/phone_test.sh FILE…      # install and run the phone test on a connected phone (adb)
scripts/phone_stack.sh FILE…     # stack JPEGs on a connected phone (adb)
```

Gradle builds the Rust engine itself (task `cargoNdkBuild`), always optimised.

## Layout

| Folder | What |
|---|---|
| `core/` | The engine, in Rust: decoding, stacking, JPEG and TIFF output, warp, sigma-clipped mean, timings. No platform code, so desktop tools can use it too |
| `android/native/` | The bridge from Kotlin to the engine (JNI) |
| `android/app/` | The Android app (Kotlin, Jetpack Compose) |
| `scripts/` | Build, test and benchmark scripts |
| `docs/` | Plan and decisions |

## Related

[Timelapse Studio](https://github.com/JingbiaoMei/TimelapseStudio) deflickers and renders timelapse
videos on the desktop. Its docs hold the stacking analysis this project starts from.

## License

MIT; see [LICENSE](LICENSE). Libraries used by the engine:

| Library | License |
|---|---|
| [rawler](https://github.com/dnglab/dnglab) (raw decoding) | LGPL-2.1 |
| [zune-jpeg](https://github.com/etemesi254/zune-image) | MIT / Apache-2.0 / Zlib |
| [jpeg-encoder](https://github.com/vstroebel/jpeg-encoder) | MIT / Apache-2.0, and the IJG license |
| [tiff](https://github.com/image-rs/image-tiff), with flate2 and miniz_oxide for compression | MIT; MIT / Apache-2.0; MIT / Apache-2.0 / Zlib |
| [rayon](https://github.com/rayon-rs/rayon), [serde_json](https://github.com/serde-rs/json), [jni-sys](https://github.com/jni-rs/jni-sys), [libc](https://github.com/rust-lang/libc) | MIT / Apache-2.0 |

This software is based in part on the work of the Independent JPEG Group (through jpeg-encoder).

The app uses AndroidX libraries (Apache-2.0). rawler is linked into the app's native library. Its
LGPL-2.1 terms are met because this project's complete source is public, so anyone can rebuild the
app with a changed rawler.
