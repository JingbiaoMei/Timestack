# Lining photos up, and other stacking techniques

2026-12-25

Can Timestack line up photos that differ by a few pixels, and which other stacking techniques are worth adding?
This page has what the literature and other apps do, tests on our own pictures, and a plan.

**Status:** steps 1 and 3 of the plan are built for Android, the web and Timelapse Studio: **Line up the photos**
(average, without passers-by, HDR) and **HDR**. [As built](#as-built) says how, and with what results. Step 2 is
built for HDR only. Lining up *stars* for raw nightscapes is separate (`core/src/align.rs`).

## Answer

Yes, and it is the best next step. A method from the 1980s and 90s (follow corners from photo to photo, then fit
one perspective transform) found the camera's movement to within 0.05 to 0.5 pixels in the tests, in under a tenth
of a second per photo. It makes **Average** and **Without passers-by** work without a tripod, which today give a
blurred picture.

![Handheld photos, stacked as they are and lined up](images/align-example.jpg)

*16 simulated handheld photos with noise and moving blocks. Top: a real landscape. Bottom: a drawn scene.*

## As built

2026-12-25

**Lining up** (`core/src/register.rs`, `core/src/stack.rs`)

- The first photo is the reference; for HDR, the middle exposure (of an even number, the brighter of the middle
  two, which shows more in the shadows).
- A photo that has not moved is used exactly as it is: tripod stacks come out bit for bit as before.
- What a photo does not cover is filled with what the others show there, or for HDR left to the others.
- If the reference has too little to follow (a plain sky), nothing is lined up rather than wrongly.

**HDR** (`core/src/fusion.rs`) is exposure fusion after Mertens, Kautz and Van Reeth, changed after looking at the
real brackets. Plain Mertens weights gave a grey sky and pale shadows, because every exposure has the same say
everywhere. Here the middle exposure sets the look:

- another exposure counts half as much for each stop it is away, and takes over only where the middle one is nearly
  black or blown out;
- it is brought 25% of the way to the middle one's brightness first, which keeps the hand-over soft;
- where a photo differs from the middle one (something moved), it counts for 1%;
- exposure differences are measured from the pictures, so photos without shooting data work too.

**Shake.** The fine detail of each photo is compared with the reference's in 8 directions, at up to 60 places, on the
steepest edges only. Below 72% in the worst direction a photo is called blurred, and it counts by the fourth power of
its detail.

**Results on the seven real brackets** (35 photos of 61 MP, by hand):

- all seven were found by themselves among 47 photos, from the shooting data: same settings but for the exposure,
  taken right after each other;
- all 35 photos lined up, with movements of 20 to 200 px, and none was left out;
- 3 were called blurred, at 63 to 69% of the detail; the others had 79% or more;
- the sky around the sun and the ground in the shade both show, judged by eye only.

| 5 handheld photos | 24 MP | 61 MP | Memory, 61 MP |
|---|---|---|---|
| Desktop, 12 threads (Windows) | | 4.5 s | 2.8 GB |
| Chrome on the same computer | 12.6 s | 26.6 s | |
| OnePlus 15, the engine alone over adb | 4.6 s | 13.2 s | 2.3 GB |

The browser and the desktop differ by 0.001 levels on average, the phone and the desktop not at all.

**Still open:** near things that shift against the background (tile shifts), a real burst at one exposure with
people passing, and photos from a phone. Raw files are merged from the JPEG inside them, not from the raw data, so a
raw merge would keep more in very bright skies.

## Real handheld photos

46 handheld photos of a mountain stream (61 MP, 16 to 21 mm): seven brackets of five exposures, some sets at one
exposure, and the same views again from a few steps away. The camera's own JPEGs were used. Every photo was
matched with every other one, 1,035 pairs, by the engine at a quarter of the size:

| Pairs | Good | In part | Refused |
|---|---|---|---|
| Same set, up to 6.6 stops apart (79) | **79** | 0 | 0 |
| Same scene, another set (361) | 77 | 46 | 238 |
| Another scene (595) | 0 | 0 | **595** |

- Within a set 55 to 95% of the corners agree; between different scenes 4% at most. The limit is 10%.
- **Too far apart is told in two steps.** First, enough corners must agree on one possible movement. Then the lined-up
  pictures are compared place by place, which gives a map: the same, different, or cannot be told (black, blown out or
  plain). Below 60% the same, the photo is refused; from 85% it is good. In the pairs looked at, the map marked
  mostly flowing water, near branches and lens flares. In the two weakest pairs it accepted, it separated the half
  that fits from the half that had shifted.
- Movement in a set was 7 to 200 px, and 670 px once.
- **CLAHE was not enough for the darkest photos**: at -3.3 stops only 4 to 8% of the corners agreed. Taking away the
  brightness around each point and dividing by the contrast there gives 55 to 65%. That makes noise stronger, so a
  smoother copy is used to compare places.
- **Lined up is not the same as sharp.** Handheld exposures of 0.8 and 2.5 s fit, but shake had blurred them: 57% and
  50% of the fine detail of the sharpest photo in the set, in the worst direction. The others had 64% or more. (From
  the prototype; the engine measures it differently, see above.)
- Time for a 61 MP photo on a desktop with 12 threads: about 0.2 s to prepare and 0.07 s to line up, after decoding.
  Not timed on a phone.
- The limits were chosen with these photos and the simulated ones below, so other photos are the real test.

## Simulated movement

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
- **Bracketed exposures** need their local contrast evened out first. With CLAHE, -3 to +3 EV all lined up within
  0.2 px (one photo tried per step); without it, 2 EV or more was refused. Real photos needed more: see above.
- The method as built, tried as a prototype on 162 simulated photos: none refused, worst error 0.9 px.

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

**Step 1: line up, for Average and Without passers-by** (Android, web and desktop, all from `core/`). Built.

1. `core/src/register.rs`: a grey picture pyramid; corners spread over a 16 x 12 grid; following them
   both ways and dropping those that do not come back; RANSAC and a homography fit; a verdict and a map of where the
   photos fit. No new library: the Rust crates found are either small or bring a large set of dependencies.
2. The first photo is the reference. First guesses: a shift from small pictures, and the previous photo's transform.
3. If a sequence moves less than about 0.3 px, nothing is resampled: tripod stacks stay exactly as today.
4. Cubic resampling. Pixels a photo does not cover are left out of the mean there.
5. A photo that cannot be lined up is left out, and the result says so ("2 photos did not match").
6. One switch, **Line up the photos**, on by default for these two kinds.

It stays off for trails, comet and darkest at first: stars move, and lining up on them would undo the trails. A
sequence with ground in it could be lined up on the ground later.

**Step 2: leave out what does not match** (the map of step 1 says where), then tile shifts, for near objects. The first
part is built for HDR; Without passers-by does it by its nature.

**Step 3: merge exposures.** Lined-up brackets, joined by exposure fusion, with a warning for photos blurred by shake.
Built.

**Check with real photos.** The brackets above cover handheld movement, wide lenses, water and wind in branches. Still
missing: a burst of 10 to 20 photos at one exposure, with people passing, and photos from a phone.

## Other techniques, in order of value

| Technique | What it gives | Needs | Verdict |
|---|---|---|---|
| **Gap filling for star trails** | Unbroken trails when the camera pauses between photos | The trail direction at each point. StarStaX estimates it from the picture and fills only along it, up to 101 px; Star Tracer computes the stars' paths from lines the user draws | Next after alignment; ours can start from the engine's star matching |
| **Exposure fusion** | One picture from dark and bright exposures, no HDR look | Alignment across exposures (works on real brackets, see above) and the Mertens weights (contrast, saturation, exposure), as in Enfuse | Built, as HDR |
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
