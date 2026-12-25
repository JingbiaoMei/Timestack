# Lining photos up, and other stacking techniques

2026-12-25

Can Timestack line up photos that differ by a few pixels, and which other stacking techniques are worth adding?
This page has what the literature and other apps do, tests on our own pictures, and a plan. **Nothing here is
built yet.** What exists: the engine lines up *stars* for raw nightscapes (`core/src/align.rs`), but the app and
the web app stack JPEGs exactly as they are.

## Answer

Yes, and it is the best next step. A method from the 1980s and 90s (follow corners from photo to photo, then fit
one perspective transform) found the camera's movement to within 0.05 to 0.5 pixels in the tests, in under a tenth
of a second per photo. It makes **Average** and **Without passers-by** work without a tripod, which today give a
blurred picture.

![Handheld photos, stacked as they are and lined up](images/align-example.jpg)

*16 simulated handheld photos with noise and moving blocks. Top: a real landscape. Bottom: a drawn scene.*

## Tests

Real photos were turned as a hand turns a camera (a 26 mm phone lens), with noise, JPEG compression, small exposure
changes and moving blocks added, so the true movement is known. The numbers come from OpenCV on a desktop
(4 threads), not from our engine. "Night" and "square" are drawn scenes; the landscape is a photo.

### Finding the movement

Median error of the transform over the picture, in pixels:

| Method | Landscape, 9 MP | Square, 0.9 MP | Night, 0.9 MP | Time, 9 MP |
|---|---|---|---|---|
| Nothing | 29 | 6.8 | 6.8 | |
| Shift only (phase correlation) | 6.5 | 1.8 | 1.8 | 21 ms |
| ORB features + RANSAC | 9.7 | 0.30 | 0.32 | 52 ms |
| ORB, then ECC refinement | 0.50 | 0.22 | 3.5 | 468 ms |
| **Corners on a grid, followed (Lucas-Kanade), then RANSAC** | **0.48** | **0.05** | **0.04** | **36 ms** |

- With heavy noise, corner following still worked on every photo; ORB found nothing at night.
- With big movements (up to 2 degrees sideways, 3 degrees of turn) it failed on 2 of 9 night photos, because the
  first guess was wrong. Trying several first guesses and refusing a match that fewer than 20% of the corners agree
  with fixed this: of 45 photos with big movements, 3 were refused and none was matched wrongly. An unrelated photo
  is refused.
- **It has to be a perspective transform.** With a wide lens, "shift, turn and scale" leaves 6 px on a steady burst
  and 27 px after big movements; perspective leaves 0.3 to 0.4 px. Its weak spot is a corner of plain sky, with
  nothing to follow: there it was up to 7 px off in the worst photo, where it hardly shows.
- **Bracketed exposures** need their local contrast evened out first (CLAHE). Then -3 to +3 EV all line up within
  0.2 px (one photo tried per step); without it, 2 EV or more is refused.

### The finished picture

16 photos, compared with the scene without noise (higher is better):

| | Landscape | Square | Night |
|---|---|---|---|
| One photo | 21.1 dB | 22.5 dB | 24.9 dB |
| Average, as they are | 21.5 dB | 22.2 dB | 31.7 dB |
| Average, lined up | 30.9 dB | 31.3 dB | 35.5 dB |
| Without passers-by, as they are | 21.7 dB | 22.5 dB | 32.8 dB |
| **Without passers-by, lined up** | **37.8 dB** | **38.2 dB** | **39.0 dB** |
| The same with the true movement | 38.1 dB | 38.2 dB | 39.0 dB |

Resampling matters: bilinear loses 0.3 to 2.4 dB and visibly softens; cubic is enough (Lanczos adds at most
0.2 dB).

### Near objects

A hand also moves sideways, so near things shift against the background and no single transform fits both. With near
objects moving up to 10 px:

| | Near objects | The rest |
|---|---|---|
| One photo | 30.1 dB | 30.1 dB |
| One transform, average | 21.8 dB (doubled) | 38.2 dB |
| + leave a photo out where it does not match the first | 31.5 dB | 38.9 dB |
| + a small shift per 32 px tile before that | 35.3 dB | 38.6 dB |

*(landscape; the square gave 30.0, 26.6, 33.2 and 34.3 dB for near objects)*

So "leave out what does not match" is the safety net: at worst a spot looks like one photo, never doubled. Tile
shifts add quality later, but only together with it.

### A tripod moves too

The Copper Building sequence (379 photos, tripod) sinks steadily by 3.5 px at 51 MP from first to last, and turns by
less than 0.04 degrees. That is invisible in a 4K time lapse (1.4 px over 12 seconds) but softens a full-size stack
a little.

## Plan

**Step 1: line up, for Average and Without passers-by** (Android, web, and later desktop, all from `core/`).

1. A new module, `core/src/register.rs`: a grey picture pyramid; corners spread over a 16 x 12 grid; following them
   both ways and dropping those that do not come back; RANSAC and a homography fit (the fit exists in
   `geometry.rs`). No new library: the Rust crates found are either small or bring a large set of dependencies.
2. The first photo is the reference. First guesses: a shift from small pictures, and the previous photo's transform.
3. If a sequence moves less than about 0.3 px, nothing is resampled: tripod stacks stay exactly as today.
4. Cubic resampling. Pixels a photo does not cover are left out of the mean there.
5. A photo that cannot be lined up is left out, and the result says so ("2 photos did not match").
6. One switch, **Line up the photos**, on by default for these two kinds.

It stays off for trails, comet and darkest at first: stars move, and lining up on them would undo the trails. A
sequence with ground in it could be lined up on the ground later.

**Step 2: leave out what does not match**, then tile shifts, for near objects.

**Check with real photos.** Every test above simulates the camera's movement. Real bursts add rolling shutter, focus
changes, wind and lens distortion, so step 1 needs a few real handheld bursts (10 to 20 photos each) before release.

## Other techniques, in order of value

| Technique | What it gives | Needs | Verdict |
|---|---|---|---|
| **Gap filling for star trails** | Unbroken trails when the camera pauses between photos | The trail direction at each point. StarStaX estimates it from the picture and fills only along it, up to 101 px; Star Tracer computes the stars' paths from lines the user draws | Next after alignment; ours can start from the engine's star matching |
| **Exposure fusion** | One picture from dark and bright exposures, no HDR look | Alignment across exposures (works, see above) and the Mertens weights (contrast, saturation, exposure), as in Enfuse | Good, small once alignment exists |
| **Focus stacking** | Macro and product photos sharp from front to back | Alignment including scale (the picture grows as focus moves), then the sharpest pixels through a Laplacian pyramid | Good; needs its own tests |
| **Time lapse steadying** | Removes a knock or wind shake | The same transforms, smoothed over time | Cheap once alignment exists; for the desktop app |
| **Nightscapes from raw** | Low-noise sky and sharp ground | Built in the engine (v2.1); waits for a real sequence with ground | As planned |
| **More resolution from a burst** | Up to 2x | Raw Bayer files and a GPU: the open implementation takes about 4 s for 20 photos of 12 MP on an RTX 3090 with 4.7 GB | Not now: it relies on the sensor's colour pattern, which JPEGs have lost |
| **HDR+ style merging** | Less noise in one night shot | Raw bursts, a noise model, tile matching and a merge in frequency space | Not needed: step 2 covers the case for JPEGs. Its sources give no licence or patent position, so check both before copying any of it |

## What other apps do

- **Affinity Photo** has a choice "Align source images", for photos "shot handheld, or if there is a slight variance
  in positioning"; it moves, turns and scales, with perspective as an option.
- **Hugin's align_image_stack** looks for 8 points in each cell of a 5 x 5 grid and drops those more than 3 px off:
  close to the method above.
- **StarStaX**'s manual has no alignment step.
- **Photoshop** aligns with Auto-Align Layers before a stack mode is chosen (from search results; Adobe's page could
  not be opened).

## Sources

- [Fast Burst Images Denoising, Liu et al. 2014](https://www.microsoft.com/en-us/research/wp-content/uploads/2016/11/FastBurstDenoising_SIGGRAPHASIA14.pdf)
  (alignment from sparse features, then keeping consistent pixels; abstract and search results only)
- [An analysis of HDR+ burst denoising, IPOL 2021](https://arxiv.org/abs/2110.09354) (partly read)
- [Implementing Handheld Burst Super-Resolution, IPOL 2023](https://www.ipol.im/pub/art/2023/460/) and
  [its code](https://github.com/Jamy-L/Handheld-Multi-Frame-Super-Resolution) (MIT)
- [Affinity Photo: image stacks](https://affinity.help/photo2ipad/en-US.lproj/pages/Stacking/stacks.html)
- [StarStaX manual](https://starstax.net/manual/) and [Star Tracer](https://tawbaware.com/startracer.htm)
- [align_image_stack manual](https://manpages.debian.org/unstable/hugin-tools/align_image_stack.1.en.html) and
  [Enfuse](https://hugin.sourceforge.io/docs/manual/Enfuse.html) (search results only)
- [Shine Stacker](https://shinestacker.readthedocs.io/en/latest/main.html), open-source focus stacking (LGPL;
  search results only)
