# Timestack plan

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
| Name | Timestack (NightStack until 2026-12-22): it stacks any moving light, by day or night, and will make time lapses |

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
       Pictures/Timestack.
     - Long jobs run in a foreground service with a wake lock and a live preview. They save a
       checkpoint every 30 s and offer to carry on after Android stops the app.
     - Checked on the S22 Ultra: 60 photos of 51 MP in 14 s, and the result is identical, pixel for
       pixel, to the same stack on the desktop.
   - Done (2026-12-15):
     - A video of the stack growing: one photo per frame, H.264 in an MP4 through the phone's
       hardware encoder (MediaCodec, not ffmpeg), 4K or HD at 24, 30 or 60 fps, ending on the
       finished picture for 2 s. The engine scales the full-resolution stack down for each frame
       (area average, BT.709 YUV 4:2:0), so trails stay as bright and thin as in the picture; a 4K
       frame takes 9 ms on the desktop. The muxer writes straight into Movies/Timestack. A video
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
   - Done (2026-12-22): the app's screens redone around the stacks it makes.
     - A home screen lists every stack made, newest first, with the stack being made on top and an
       unfinished one offered to carry on. The list is kept in the app's files with a preview of
       each; a stack deleted from the gallery drops out of it.
     - A new stack takes three steps: the photos, shown as small pictures (tap one to leave it
       out); what to make, each kind with a small drawing; and how to save it. The choices are
       remembered.
     - While stacking, the stack fills the screen and can be zoomed; Cancel asks first. The
       finished stack opens full screen (zoom, Open, Share, and Delete through Android's own
       question), from the JPEG itself at up to 4096 pixels, or from the preview for a TIFF.
     - The phone test moved into Settings. Folder and photo permissions are now also given back
       when a stack finishes, not only when it fails or a new one replaces it.
     - Light and dark themes: the phone's by default, or fixed in Settings. Pictures are always shown
       on black, with light status bar icons.
     - The kinds are named for what they make with any moving light, not only stars: Trails
       (lighten), Comet trails and Average (mean). Files are named `_trails_`, `_comet_` and
       `_average_`.
     - Checked on the OnePlus 15 over adb: every screen, leaving photos out, a stack started,
       watched, finished, zoomed, deleted (picture and video) and cancelled (no video left behind),
       1,200 photos with an HD video in 16 s, and the permissions given back.
   - Done (2026-12-22): Stack and Time lapse.
     - The home screen starts with two buttons, Stack (a picture) and Time lapse (a video), above
       the list; the welcome text is gone.
     - A time lapse is plain (the engine's new `latest` mode: the "stack" is the latest photo), with
       comet trails, or with trails building up (ending on the finished picture for 2 s, and able
       to save that picture too). Its steps are Photos, Style and Video; the Save step of a stack
       no longer offers a video.
     - The list, viewer and notification name what was made ("Comet time lapse"); a time lapse
       opens with a play button. Files: `_timelapse_`, `_comet_`, `_trails_` in Movies/Timestack.
   - Done (2026-12-23): Stack and time lapse, a third button below the two: a picture and a video
     from the same photos in one go. Its last step has the picture's format and a video that is a
     plain time lapse (the engine makes those frames from each photo as it is, beside the stack) or
     shows the stack building up. A time lapse no longer saves its picture: this does.
     - Checked on the OnePlus 15: every kind through scripts/phone_stack.sh, the plain video's last
       frame matching the last photo and not the trails, and the screens (through a debug-only adb
       hook that opens a new screen with test photos chosen, so no screenshot shows the phone's own
       photos). OnePlus drops an app's log lines after the video encoder logs a lot, so the app
       also writes each job's log to last-job.log for the script.
   - Done (2026-12-24): two more kinds, **Without passers-by** and **Darkest**.
     - Darkest (engine mode `darken`) keeps the darkest value of each pixel, as Photoshop's
       Minimum: passing lights disappear and shadows add up. It builds up like the others.
     - Without passers-by (engine mode `median`) keeps, for each pixel, the mean of the values
       within 3 robust standard deviations of their median (from the median absolute deviation,
       never below the photos' own noise, nor one level): unlike a plain median it keeps the
       noise reduction of the photos it agrees with, and a person in up to half the photos at a
       pixel is dropped. It needs every photo at once, so the engine keeps each decoded photo in
       one file in the app's folder (8-bit, 150 MB for 50 MP; the app checks the room first) and
       holds only their sums in memory (16-bit: 255 x 256 photos fits), shown as the average
       while photos are read. Then it is finished strip by strip, each strip reading its rows from
       every photo, with "Comparing the photos" and a percentage on the screen and in the
       notification; a checkpoint can be saved part way, and carries on comparing where it
       stopped. Up to 256 photos (the app says so on the Stack step). Its video can only be
       plain, as the picture is only known at the end.
     - The noise it clips by is measured once, from up to 8 pairs of photos on 64 rows spread down
       the picture. The noise measure from v2 had bins too narrow for 8-bit values: with whole
       levels, a narrow bin often holds only even sums of two values, so only even differences,
       and the fit favoured the bins that looked quieter (1.34 levels measured for 2.0). 8-bit
       values now go in bins 4 levels wide (2.04 for 2.0); 16-bit raw frames are binned as before.
     - The per-pixel work runs on bytes (insertion sort under 48 photos, counting from 48 up): as
       fast as on floats for 24 photos, 2.2 times as fast for 256.
     - Checked: a synthetic street with people walking through (one standing still for a third of
       the photos) comes out within 0.01 levels of the mean of the photos with nobody there,
       where the plain average is 30 levels off; checkpoints while adding and while finishing
       carry on to the same result. On the OnePlus 15 the results match the desktop's byte for
       byte (JPEG and TIFF), and the kept photos are deleted afterwards. 24 photos of 38 MP took
       11.6 s: reading 2.2 s (10.8 photos/s), comparing 8.3 s, writing 0.9 s. The screens with the
       new kinds were checked on the OnePlus.
   - Not planned: Photoshop's other stack modes (range, variance, entropy and so on) are for
     science, not pictures. Later: gap filling for star trails shot with pauses between photos.
   - Done (2026-12-24): languages. The text moved into Android's string files (192 entries, with
     plurals and notes for translators), translated into Simplified and Traditional Chinese,
     Japanese, Korean, Spanish, Portuguese (Brazilian), French, German and Russian. Names come
     from the photographers' own words and Photoshop's (堆栈, 比較明合成, Strichspuren, треки); a
     script checks every file against the English for names, placeholders and each language's
     plural forms. Titles are worked out when shown, so the list follows a change of language;
     the photo's EXIF description stays English (EXIF text is ASCII). Settings has a Language
     row that opens Android's per-app language choice (Android 13+, from `locales_config.xml`).
     The phone test and the engine's own messages stay in English. Arabic and Hebrew (right to
     left) are for later. The screens were checked on the OnePlus in English, Simplified Chinese,
     French, German and Japanese: nothing cut off. The translations have not been read by native
     speakers yet.
   - Done (2026-12-24): a time lapse on its own can also be Average building up or Darkest
     building up, as it already could beside a stack (titles "Average time lapse" and "Darkest
     time lapse", files `_average_` and `_darkest_`).
   - Ready to release (2026-12-24): version 1.0.0.
     - Signed with a release key kept outside git (`.api_keys/`); without it a release build stays
       unsigned.
     - Shrunk by R8 with the names kept, so crash reports stay readable: 9.9 MB, where the debug APK
       takes 41 MB. On the OnePlus 15, a median stack with a video, a darkest time lapse, a comet TIFF
       and trails with a video all ran with the shrunk code.
     - The licences of everything inside the app are listed under Settings, from Cargo.lock
       (`scripts/licenses.py`; CI checks that the list is current).
3. **v2: nightscapes from raw files.** Started 2026-12-21. A nightscape is 10 to 30 frames of the
   same view from a tripod; the sky turns between frames and the ground does not, so the two are
   stacked apart and joined along the horizon. The pipeline:
   1. **Develop** each raw to linear camera RGB: rawler decodes it; for Bayer sensors the engine
      applies the black and white levels and demosaics in 16-bit integers itself (Malvar, He and
      Cutler's filter, on white-balanced values), cropped to the camera's default area; other
      sensors go through rawler's develop. Hot pixels are found first, in the average of up to five
      raw frames spread through the sequence, and replaced in every frame by the median of their
      nearest pixels of the same colour before the demosaic. White balance and the colour matrix
      are left for the result, so bright stars keep their headroom. Each developed frame goes to
      the app's cache as 16-bit (366 MB for 61 MP), so memory holds one frame at a time.
   2. **Find stars** on a 2x2-binned luminance image: subtract the background (a median per tile,
      interpolated), smooth lightly, keep local maxima above 5 sigma of the local noise, and
      centroid them. Drop hot pixels (too sharp) and trails (too long). Keep the brightest few
      hundred.
   3. **Match** each frame to a reference (the middle frame, so no frame is far from it) with
      triangles of neighbouring stars, as astroalign does: triangle shapes give candidate matches,
      RANSAC keeps the transform most stars agree with, and a homography is fitted to all matched
      stars. A homography is exact for a camera turning on a tripod with a distortion-free lens;
      lights on the ground do not move with the sky and drop out as outliers. Wide-angle distortion
      gets a correction (a low-order polynomial or a grid of homographies) if residuals show it.
   4. **Stack in strips:** for each band of rows, read the rows each frame needs from the cache, warp
      them onto the reference and take the mean without outliers (the sky); take the same mean of
      the same rows unwarped (the ground). This needs a few MB per frame. Median comes here too.
   5. **Join and save:** blend sky and ground with a feathered mask, apply white balance and the
      colour matrix, and save a 16-bit TIFF, or a linear DNG that Lightroom develops like a raw
      (rawler writes DNG).

   Milestones:
   - **v2.1, the engine on the desktop:** steps 1 to 4 and a desktop example, with tests on
     synthetic star fields of known motion and checks on real frames.
   - **v2.2, in the app:** import ARW and DNG files, run in the foreground service, progress and
     preview, TIFF output.
   - **v2.3, the sky mask:** a small on-device segmentation model, and a brush to fix it.
   - **v2.4, quality:** DNG output, distortion correction, better resampling than bilinear, frame
     weighting.

   Progress on v2.1 (2026-12-21): the engine modules are written and tested (`develop`, `stars`,
   `align`, `geometry`, `nightscape`, `color`), with `scripts/nightscape_desktop.sh` to run them.
   What the tests and real frames taught so far:
   - **Spread the triangle stars.** Triangles from the brightest stars alone can all come from
     bright lights on the ground, which agree on "no motion". The stars for triangles are the
     brightest in each cell of a 7 x 7 grid instead.
   - **Chain, then refine.** Through a 14 mm lens the sky's motion over a few minutes is far from
     a turn and a shift (over 20 px off at the corners), so each frame is matched to its neighbour
     and the chained guess is refined against the reference.
   - **Leave out what stands still.** Between neighbouring frames the sky moves only a few pixels,
     so still points on the ground would pull the fit towards a compromise. Points at the same
     place in the first, middle and last frames are dropped, and a transform is scored by how many
     stars it fits within 2 px, which a compromise fits poorly.
   - **Clip around the median for few frames.** With N frames a lone satellite lies at most
     (N - 1) / sqrt(N) standard deviations from the plain mean, under 2.5 for 7 frames, so plain
     kappa-sigma clipping never removes it. From 7 frames up the brightest and faintest values are
     tested against the others (leave one out); below that the spread is taken around the median.
   - **Real frames** (Sony A7CR at 35 mm and 150 mm, from Turkey, not a proper nightscape
     sequence): 500 stars a frame, matched at 0.3 to 1 px; stars in the stack are as narrow as in
     one frame (FWHM 5.1 against 5.2 px).

   Progress on 2026-12-22, speed and synthetic tests:
   - **Our own demosaic.** rawler's develop works in 32-bit floats through several frame-sized
     copies: 0.5 to 0.9 s for a 61 MP A7CR frame on the desktop, after a 0.1 s decode. Levels and
     a Malvar-He-Cutler demosaic in 16-bit integers, with one padded copy, take the whole develop
     (decode included) to 0.12 s. On a Turkey frame the stars agree with rawler's PPG: the same
     494 of 500 found, 0.03 px apart (median), FWHM 5.16 against 5.21 px, flux within 1%.
     Demosaicing on white-balanced values keeps the gradient correction from mixing up colours of
     different strength; the balance comes back out afterwards. Tests: flat colour comes back
     exactly in all four Bayer patterns at odd and even crops; a star's centre moves by under
     0.03 px.
   - **TIFF strips compressed on all cores:** 3.7 s to 0.6 s for a 61 MP 16-bit TIFF, the same size,
     read back identically by ffmpeg. v1's mean TIFF uses the same writer.
   - **A noise floor for the clipping.** A synthetic test showed the robust mean losing 5 to 25%
     of the frames' worth (75% left with 3 frames, 84% with 7, 93% with 20): a spread measured from
     a few values per pixel is often too small, so good values get rejected. Each strip now
     measures its noise by brightness (the median difference between two frames over many pixels,
     a line of variance against level), and the clipping never assumes less spread than that.
     Efficiency is now 95 to 98% at every count; satellites go as before.
   - **Tighter refinement.** An end-to-end synthetic test (a 14 mm wide-angle sky turning 0.5
     degrees a frame through an RGGB sensor with shot and read noise, a checkered ground that
     makes 60-odd false stars per frame, a satellite) found the frames next to the reference worst
     aligned, up to 0.6 px off: the sky moves only 1.5 px between them, so ground points still fell
     within the 2 px fit. Refinement now keeps to three times the median residual (0.5 to 2 px), and
     every frame lines up within 0.12 px of the true motion. The same test checks that stars stay
     as sharp as in one frame, noise drops by the square root of the frame count, the satellite
     goes and lights on the ground keep their brightness.
   - **Three Turkey frames start to end: 14.4 s before, 5.2 s now** on the desktop: develop 0.37 s
     a frame, stack 2.3 s, both TIFFs and previews 1.6 s.
   - **On the OnePlus 15** (the desktop example built for Android, run over adb on the three Turkey
     frames and copies of them): 3 frames take 12.5 to 14.3 s start to end, 6 take 18.2 s and 12
     take 27.9 s. Develop and star finding take 0.9 to 1.1 s a frame, alignment 0.02 to 0.11 s in
     all, and stacking 8.2, 10.1 and 14.2 s: about 0.67 s for each frame more. A 300-frame sequence
     would take around 8 minutes before heat slows it. Peak memory was 1.18, 1.19 and 1.46 GB, about
     45 MB more per frame with 256-row strips, so long sequences need strips sized to a memory budget.
     The alignment matches the desktop's to the last digit shown.
   - **Big jumps in alignment.** The 6- and 12-frame runs repeated the Turkey frames, so the
     sequence jumped 7 degrees between neighbours, and copies of one frame failed to line up
     straight to the reference. Two causes, both found again in a synthetic test of direct matches
     across 5 and 7 degrees through a 14 mm lens:
     - The triangles came from the brightest star in each of 49 grid cells. When the sky turns a
       few degrees, the corners move hundreds of pixels (370 to 1340 px in the test) and most cells
       pick a different star, so the frames share few triangles: 8 of 20 matched at 5 degrees, 4 of
       20 at 7. Matching now uses
       100 stars and tries 300 if that fails: 20 of 20 at 5 degrees and 18 or more of 20 at 7, at a
       few milliseconds more per hard pair. Neighbouring frames still match on the first try.
     - Worse, a transform fitted to a few chance pairs was accepted. It had 10 to 42 matches of 500
       stars and was up to 900 px wrong, and that frame would have been stacked into the sky. A match
       now needs 20% of the stars of the frame with fewer. Real matches find 75% or more on the
       synthetic skies and 49% on the hardest real pair. A refused frame still goes into the ground
       stack.
   - **Hot pixels.** The ground stack kept them: they sit in the same place in every frame, so the
     clipping takes them for signal. They are now found before developing, in the average of up to
     five raw frames spread through the sequence. Averaging lowers the noise, so warm pixels a few
     standard deviations above the sky in each frame stand out, as they would in a stack of many.
     A hot pixel is a lone spike of one pixel, and steady:

     - well above the median of its 8 nearest pixels of its colour, and above the second
       brightest of them;
     - with those 8 no brighter than the same colour further out;
     - with the 8 pixels touching it (the other colours) dark;
     - with its brightest frame not far above the average.

     Each frame then has them replaced by the median of their 8 nearest of the same colour before
     the demosaic, so no coloured dot is left.

     - On the three Turkey frames, about 26,700 were found (0.04% of the sensor), in 0.6 to 0.9 s
       on the desktop and 1.3 to 1.5 s on the OnePlus 15. 94% stand above one standard deviation
       in every frame (median 3.9), and none comes from one frame alone. In the ground stack they
       stood 4.9 standard deviations above their surroundings (median, 77% above 4); now they
       stand 0.5, as random pixels do. The stars are unchanged. Smoothing them over adds about
       10 ms to a frame's develop.
     - The synthetic tests found three things that passed for hot pixels, now handled:
       - corners of sharp shapes that do not move (a checkered ground): in the average their
         contrast passes for a spike, but they have pixels as bright as themselves among their 8
         nearest;
       - faint stars right at the threshold: they are now judged by the average of the pixels
         touching them, not the brightest;
       - light in one frame only, which the steadiness test removes.
     - Over 40 synthetic skies with 5 frames, nothing was taken wrongly. Warm pixels of 4 to 5
       standard deviations a frame were found 70 to 100% of the time, less where stars crowd.
       Stronger ones were always found unless a bright star crossed them (3 skies of 40).
     - The end-to-end test now has six hot pixels, from 6 standard deviations to burnt out: all are
       found, nothing else is, and no dot is left in the ground stack.
   - v2.1 is done apart from a real nightscape sequence (10 or more frames of one view, with
     ground) to check the whole result and the join along a mask. That waits until there is one.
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

Without passers-by on the OnePlus 15 (2026-12-24), 24 photos upscaled to 38 MP (8192 x 4608),
phone locked: 11.6 s, of which comparing the photos took 8.3 s. The same 24 photos at 3.2 MP
(2400 x 1350): 1.5 s, comparing 0.7 s. Comparing costs about the same per pixel and photo at
either size, so 30 photos of 50 MP should take about 14 s.

The OnePlus 15 is two to three times as fast as the S22 Ultra here.

## Open questions

- Does the OnePlus 15's camera app save DNGs that rawler reads? The S22 Ultra's DNGs work.
