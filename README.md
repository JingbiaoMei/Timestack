# Timestack

2026-12-12

**Many photos in, one picture or video out.** Timestack turns a sequence of photos into star trails, light
trails, long-exposure looks, scenes without the people walking through them, HDR pictures and time
lapses. It runs in your browser or on your Android phone. Its sister app Timelapse Studio, for Windows,
macOS and Linux, stacks photos too, and turns a sequence into a video without flicker. Your photos stay
with you: there is no account, no upload and no server.

![Star trails building up photo by photo over a road with car lights](docs/images/trails-building-up.gif)

**[Website](https://timestack-app.github.io/)** ·
**[Open in your browser](https://timestack-app.github.io/app/)** ·
**[Download for Android](https://github.com/JingbiaoMei/Timestack/releases/latest)** ·
**[Timelapse Studio for computers](desktop/README.md)** ·
[Guide](docs/20261224-guide.md) · [What's new](CHANGELOG.md)

## What it makes

### At night

| One of 120 photos | Trails | Comet trails |
|---|---|---|
| ![A starry sky over hills](docs/images/night-one-photo.jpg) | ![Long star trails](docs/images/night-trails.jpg) | ![Stars with short fading tails](docs/images/night-comet.jpg) |
| | The brightest value of each pixel: stars, cars and planes draw their paths. | Trails that fade, over as many photos as you choose. |

### In a busy place

| One of 30 photos | Average | Without passers-by |
|---|---|---|
| ![A square with people walking](docs/images/square-one-photo.jpg) | ![The same square with faint blurs](docs/images/square-average.jpg) | ![The same square, empty](docs/images/square-without-passers-by.jpg) |
| | Less noise, smooth water and clouds; people blur into ghosts. | What most of the photos show at each pixel: people and cars disappear. |

### At sunset

| One of 95 photos | Trails | Average |
|---|---|---|
| ![Trees under a sunset sky](docs/images/sunset-one-photo.jpg) | ![Clouds drawn into pink streaks](docs/images/sunset-trails.jpg) | ![A smooth, silky sky](docs/images/sunset-average.jpg) |

### Against the light

| The middle one of 5 exposures | HDR |
|---|---|
| ![Mountains under a blown-out sky](docs/images/valley-one-photo.jpg) | ![The same view with the sun and clouds visible](docs/images/valley-hdr.jpg) |
| | Different exposures in one natural-looking picture: for photos shot with exposure bracketing. |

There is also **Darkest**, the opposite of Trails: passing lights disappear.

On Android and in Timelapse Studio, but not in the browser yet:

- **HDR from raw files:** the photos' raw data are merged before anything is lost to a JPEG. Save a JPEG, a
  16-bit TIFF, or a linear DNG to develop yourself. [How it works](docs/20261226-raw-hdr.md).
- **Nightscape** (experimental): sharp stars and sharp ground from 10 to 30 photos on a tripod, raw or JPEG,
  with a brush to correct where the sky ends. It has been tried on real nights with trees, fields and
  buildings, but not yet with mountains. [How it works](docs/20261226-nightscape.md).

**No tripod needed** for Average, Without passers-by and HDR: photos taken by hand are lined up, and a photo that
shows something else is left out.

<sub>The sunset is real, taken with a Sony A7CR. The night, the square and the valley are simulated photos
([scripts/demo_frames.py](scripts/demo_frames.py)). All were stacked by Timestack's own engine.</sub>

**All but HDR and Nightscape can be a time lapse too**, in 4K or HD: plain, with comet trails, or with the trails,
average or darkest building up as above. (Without passers-by comes with a plain one.) A picture and a
video can be made at once, from the same photos.

## On Android

| Choose what to make | Pick a kind | Choose how to save it | Done |
|---|---|---|---|
| ![Home screen](docs/images/app-home.jpg) | ![Kinds of stack](docs/images/app-kinds.jpg) | ![JPEG or TIFF, and the video's size](docs/images/app-save.jpg) | ![A finished time lapse](docs/images/app-result.jpg) |

- **Fast:** 60 photos of 51 megapixels stack in about 6 seconds on a OnePlus 15.
- **Full quality:** full-size JPEGs that keep the camera, lens, settings, time and place, or 16-bit TIFFs.
- **Works in the background,** with the screen off, and picks up a stack from its last checkpoint if
  Android stops it.
- **Private:** everything stays on the phone. The app cannot use the internet at all.
- **Ten languages:** English, 简体中文, 繁體中文, 日本語, 한국어, Español, Português, Français, Deutsch and
  Русский. No native speaker has checked the translations yet; corrections are welcome.

## In your browser

**<https://timestack-app.github.io/app/>** makes the same pictures and videos on any computer or phone
with a recent browser; there is nothing to install. The photos are read and stacked by the page itself (the
same Rust engine, as WebAssembly) and never uploaded: the page is not even allowed to contact another
server. No photos at hand? It has three samples to try.

- 24 photos of 51 megapixels take about 6 s in Chrome on a 12-core computer, or 21 s without passers-by. An
  HDR picture from 5 handheld photos of 24 megapixels takes about 13 s.
- Tested in Chrome, Firefox and Safari's engine on a computer. Phones have not been tried yet. Videos need
  the browser's own encoder; without one, pictures still work.
- Keep the tab open until it is done; unlike the Android app, it cannot carry on later.

It is a folder of plain files (`scripts/build_web.sh`), so anyone can host a copy.

## On your computer: Timelapse Studio

![Timelapse Studio, with the brightness of every frame and the smooth target curve](desktop/docs/screenshot.png)

[Timelapse Studio](desktop/README.md) removes the flicker from a long time lapse, such as a sunset, and
renders it as H.264, H.265 or ProRes video. You tune the brightness curve on a chart, and whole lists of
folders render from the command line. It also makes every kind of stack above, from JPEGs or raw files, and
finds the sets of exposures in a folder by itself. For Windows, macOS and Linux:
[downloads and guide](desktop/README.md).

## Install on Android

Timestack runs on 64-bit ARM phones with Android 12 or newer.

1. On the phone, download `timestack-….apk` from the
   [latest release](https://github.com/JingbiaoMei/Timestack/releases/latest).
2. Open it, and allow installing from that source when Android asks.

To update, install a newer release the same way; everything already made is kept.

## Tips

- Use a tripod for trails and time lapses. For the other kinds, hold the camera steady and stay in one spot:
  the photos are lined up, but things close to the camera shift when it moves sideways.
- For HDR, use the camera's exposure bracketing: 3 or 5 photos, 1 to 2 stops apart, shot quickly.
- For star trails, take many exposures of 10 to 30 s with no pause between them. For traffic or silky
  water, a few seconds each. For an empty square, 10 or more photos, a few seconds apart.
- It reads JPEGs: from a camera through a USB-C card reader, or the phone's own. For HDR and Nightscape, the
  Android app and Timelapse Studio also develop raw files (ARW, DNG and others).

The [guide](docs/20261224-guide.md) goes through every step and setting.

## What is next

- **An iPhone and iPad app.** It is in `ios/` and passes its tests in Apple's simulators, but has not been tried on a
  real iPhone. [How it is built](docs/20261226-ios.md).
- **A HarmonyOS app.** It has been started.
- **Later:** shooting inside the app, on phones that allow long exposures.

Deep-sky astrophotography is not planned; [Siril](https://siril.org) does it well. The reasoning,
decisions and measurements are in [the plan](docs/20261212-plan.md).

## For developers

One repository holds the whole family:

| Folder | What |
|---|---|
| `core/` | The engine that all the apps share, in Rust |
| `android/` | The Android app, in Kotlin with Jetpack Compose |
| `web/` | The web app, in plain JavaScript |
| `ios/` | The iPhone and iPad app, in Swift with SwiftUI; not released yet |
| `desktop/` | Timelapse Studio, in Python with Qt; it stacks with the shared engine |

[Building Timestack](docs/20261224-building.md) covers building, testing, releasing and the layout of the
repository; [The phone test](docs/20261224-phone-test.md) measures how fast a phone stacks and what its
cameras allow.

## License

MIT; see [LICENSE](LICENSE). The licences of everything inside the Android app are in the app, under
**Settings → Open source licences**; those in Timelapse Studio are in its
[notices](desktop/THIRD_PARTY_NOTICES.md). The main libraries used by the engine:

| Library | License |
|---|---|
| [rawler](https://github.com/dnglab/dnglab) (raw decoding) | LGPL-2.1 |
| [zune-jpeg](https://github.com/etemesi254/zune-image) | MIT / Apache-2.0 / Zlib |
| [jpeg-encoder](https://github.com/vstroebel/jpeg-encoder) | MIT / Apache-2.0, and the IJG license |
| [tiff](https://github.com/image-rs/image-tiff), with flate2 and miniz_oxide for compression | MIT; MIT / Apache-2.0; MIT / Apache-2.0 / Zlib |
| [rayon](https://github.com/rayon-rs/rayon), [serde_json](https://github.com/serde-rs/json), [jni-sys](https://github.com/jni-rs/jni-sys), [libc](https://github.com/rust-lang/libc) | MIT / Apache-2.0 |

This software is based in part on the work of the Independent JPEG Group (through jpeg-encoder).

The app uses AndroidX libraries and icons from [Material Symbols](https://fonts.google.com/icons)
(both Apache-2.0). rawler is linked into the app's native library and Timelapse Studio's
engine. Its LGPL-2.1 terms are met because this project's complete source is public, so anyone
can rebuild the apps with a changed rawler.
