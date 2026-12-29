# Changelog

## 1.2.1 - 2026-12-29

For Android.

- **Nightscape works much better on real nights.** Bushes, bare trees and buildings are no longer taken for sky in
  part, and stars beside a tree are points instead of short trails. Faint distant ridges are followed better, and when
  the border is uncertain, the app asks you to check it.
- **Burnt-out lamps, windows and walls are white** in a Nightscape from raw files, not pink.
- **Nightscapes from portrait raw files are upright.** They came out sideways, and the app looked for the ground
  on the wrong side, unless the files were DNGs.
- Fewer coloured specks along the skyline, and less of a fine grid on brightly lit walls.

## 1.2.0 - 2026-12-29

For Android. In the browser, HDR still reads JPEGs, and there is no Nightscape yet.

- **HDR from raw files.** Choose the raw files of one bracket (ARW, DNG and others) instead of its JPEGs. The
  picture follows the camera's colours and keeps the sun white. Save it as a JPEG, a 16-bit TIFF, or a **linear
  DNG** to develop in a raw editor.
- **Nightscape** (experimental): a new kind of stack with sharp stars and sharp ground, from 10 to 30 raw files or
  JPEGs taken on a tripod at one exposure. The app finds the sky by itself, says when to check the border, and
  **Correct the sky** paints over mistakes without stacking again. So far it has only been tried on simulated
  nightscapes and on star photos without ground. A faint distant ridge, almost as bright as the sky, can be taken
  for sky without a warning, and then looks blurred; **Correct the sky** can fix it.
- **Big 16-bit TIFFs are saved up to 20 seconds sooner:** Android's gallery no longer reads the whole file first.

## 1.1.0 - 2026-12-26

For Android, and in the browser at the same time.

- **HDR**: a new kind of stack. Different exposures of the same view become one picture in which both a bright
  sky and dark ground show well, with a natural look. For photos shot with exposure bracketing, usually 3 or 5;
  the photos chosen make one picture.
- **Line up the photos**: Average, Without passers-by and HDR no longer need a tripod. Each photo is moved,
  turned and tilted to fit the others. A photo that shows something else, or was taken from too far away, is left
  out, and the result says so. Photos from a tripod stay exactly as they are. A switch turns it off.
- HDR counts photos blurred by camera shake for less, and says which they were.
- **Big pictures are as sharp in the app as in the gallery.** The app showed a smaller copy of them, a third as
  wide for 61 megapixels, so they looked soft next to the same picture opened elsewhere. Now it shows every pixel
  when zoomed in. A 16-bit TIFF is shown from a larger preview. In the browser, a zoomed picture uses the full
  resolution of phone and laptop screens.
- In the browser: a third sample, a sunny valley at five exposures.

## 1.0.2 - 2026-12-25

For Android, and in the browser at the same time.

- Videos made from photos in Display P3 (many phones) or Adobe RGB show the photos' colours, instead of
  slightly duller ones.
- Adobe RGB photos straight from a camera, which often carry no colour profile but only a mark in their
  details, are recognised, for pictures and videos.
- In the browser, the picture shown while stacking has the right colours for such photos too, and videos of
  trails building up finish sooner.

Ordinary (sRGB) photos come out as before.

## 1.0.1 - 2026-12-24

For Android. It installs over 1.0.0 and keeps the app's list.

- Pictures keep the photos' colour profile, so photos in Display P3 (many phones) or Adobe RGB no longer
  come out duller than they are.
- Fixed: the app closed when a picture or video was opened or shared from its page after being deleted in
  the gallery. It now says that the file is gone, and drops it from the list.

Good to know:

- Videos do not use the colour profile yet: from Display P3 or Adobe RGB photos they still come out
  slightly duller. Ordinary (sRGB) photos are not affected.

New beside the app: Timestack [in the browser](https://jingbiaomei.github.io/Timestack/), which makes the
same stacks and time lapses, with the photos staying on your device.

## 1.0.0 - 2026-12-24

The first release: stacks and time lapses from a sequence of JPEGs, on the phone, with no account and no
internet access.

- **Stacks**
  - **Trails**: the brightest value of each pixel, for trails of stars, cars or planes.
  - **Comet trails**: trails that fade over a number of photos you choose.
  - **Average**: less noise, and smooth water and clouds.
  - **Without passers-by**: people and cars passing through disappear (up to 256 photos).
  - **Darkest**: the darkest value of each pixel, so passing lights disappear.
  - Saved as a JPEG with the first photo's camera, lens, settings, time and place, or as a 16-bit TIFF.
- **Time lapses** in 4K or HD at 24, 30 or 60 frames a second: plain, with comet trails, or with the
  trails, average or darkest building up.
- **Both at once**, from the same photos in one pass.
- Carries on with the screen off or in another app, and from its last checkpoint if Android stops it
  (anything with a video starts again).
- Light and dark themes, and ten languages: English, Simplified and Traditional Chinese, Japanese,
  Korean, Spanish, Portuguese, French, German and Russian.
- A phone test that measures how fast a phone stacks and what its cameras allow.

Good to know:

- It needs a 64-bit ARM phone with Android 12 or newer. It was tested on a OnePlus 15, and its earlier
  test versions on a Galaxy S22 Ultra.
- It does not align photos: use a tripod.
- It reads JPEGs only. Raw files are next.
- It does not keep a photo's colour profile yet. Ordinary (sRGB) photos are not affected, but photos in
  Display P3 (many phones) or Adobe RGB come out slightly duller. This will be fixed next.
- No native speaker has checked the translations yet. Corrections are welcome.
