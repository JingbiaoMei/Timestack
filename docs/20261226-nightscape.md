# Nightscape

2026-12-26

## Enclosed foregrounds, 2026-12-29

Four additional ground marks exposed an error in the field revision. It admitted
a whole smooth patch enclosed by ground if the colour resembled the top of
the sky. Its light was only 35–41% of the open sky above it. None of the four
patches contained a matched star. The original marks had missed the problem.

The fix is confined to Nightscape. In the textured foreground pass, collect
the lowest open sky in each column and the average at each height. A gap
must pass the colour test and a majority of its samples must also fit the
light. Allow a quarter below the column reference and a quarter above the
brighter of the two references, so a glow can get stronger towards the ground.
A mismatch prompts **Check the border between sky and ground**.

A border sample touches the other side horizontally or vertically. I count
both sides. A **thread** is a sample that belongs to no solid 2 × 2 square
of its own side, extending the last pixel at the image edge. This includes
**dots** with no matching neighbour among the eight around them. Real twigs
can count as threads too. On the textured mask, if more than one in ten
interior border samples is a thread before cleanup, ask for a check even
if the result looks smooth. Only solid neighbours in a 5 × 5 window vote
at transitions. Remove residual threads on each side in turn. Restore a
disputed star with its immediate neighbours so its core stays together.
The mask on small pictures and the brush are unchanged.

### All field marks and borders

The four new ground marks were all 100% in the release. In round 3
real scene 4 fell to 6.31% and 8.02%, real scene 5 to 8.15% and 13.96%.
They are **100% again**. Both pictures now request a border check.
All 48 marks exceed 98%. The lowest was 98.109%. The largest loss was
0.029 percentage points (real scene 1, eighth mark, 98.509% → 98.480%).
The longest uninterrupted vertical transition was 46 pixels. Both marked
sky areas in scene 6 and every pixel in scene 7 were still sky.

Each cell gives isolated dots, total thread pixels including those dots,
and all border pixels. Counts use the whole mask, including the frame
edges, before any painting. The last column also gives the thread share.

| Real scene | Release | Round 3 | Round 4 |
|---|---:|---:|---:|
| 1 | 3064 / 32949 / 252420 | 554 / 9879 / 130671 | 0 / 13 / 99947 (0.013%) |
| 2 | 916 / 17975 / 180506 | 398 / 7395 / 123838 | 0 / 17 / 99099 (0.017%) |
| 3 | 1788 / 28825 / 211035 | 404 / 3392 / 27528 | 0 / 1 / 19254 (0.005%) |
| 4 | 280 / 5011 / 52094 | 550 / 6513 / 35702 | 0 / 0 / 15516 (0%) |
| 5 | 389 / 6758 / 59172 | 740 / 7872 / 37424 | 0 / 0 / 15566 (0%) |
| 6 | 82 / 4300 / 67887 | 177 / 2377 / 25693 | 0 / 0 / 18884 (0%) |
| 7 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 (no border) |

In the reported strip alone, there were 213 → 1499 → 0 thread pixels
in real scene 4 and 340 → 2260 → 0 in real scene 5. The revised masks
still have 309 and 314 border pixels there. The count includes the entire
strip in all three versions.

Warnings increased from two to five of the seven scenes. The new checks
flagged real scenes 3, 4 and 5 even though every mark now passes. They
record doubt about the automatic choice before smoothing.

### A second check in the finished picture

A clean mask can still leave noise where only the middle frame contributes
to the sky. I counted a **colour spike** when any of R−G, G−B or B−R at a
border sample was more than eight levels outside the range of its available
eight neighbours. Values are on a 0–255 scale. I measured both the joined
16-bit layers and the decoded JPEG, using all borders including the frame
edges. This test is independent of the thread count.

After the mask change alone, the two 16-bit joins still had 3 and 23 spikes.
At raw sky pixels touching ground, the new colour pass checks for an isolated
excursion outside the adjacent sky colours. It moves colour two thirds of
the way towards their mean, keeping the weighted light level. It skips
bright peaks, strong colour edges and gaps with fewer than three supporting
samples. Ground, open sky and JPEG inputs bypass it. It keeps two rows of
corrections, so a change cannot influence the next row.

| Real scene and output | Release | Round 3 | Round 4 |
|---|---:|---:|---:|
| 4, 16-bit | 1335 | 69 | 0 |
| 4, JPEG | 1121 | 3 | 0 |
| 5, 16-bit | 1385 | 310 | 0 |
| 5, JPEG | 953 | 27 | 0 |

The largest excursions remaining were 5.6 and 6.0 levels in 16-bit output,
4 and 5 in JPEG. These are numerical tests for isolated specks. They cannot
rule out every visible defect, or distinguish a true coloured point source
from a speck. Tight gaps and fine branches can lose detail when smoothed.
Spikes also fell on the other borders. The 16-bit / JPEG counts were
193 / 102 → 53 / 53 in real scene 1, 66 / 16 → 15 / 8 in scene 2,
113 / 64 → 54 / 45 in scene 3 and 1 / 0 → 0 / 0 in scene 6.

As a check independent of where the mask puts the border, I repeated the
test over **all 66,000 pixels** of the same right-edge strip in each
version. To separate existing colour detail from changes due to joining,
I also saved the entire picture with the ground brush covering it. I
counted spikes above eight levels that also exceeded the spike at the
same point in that ground-only picture by more than eight. Both JPEGs
used the same quality. The 16-bit counts for release → round 3 → round 4
were 2 → 23 → 0 and 9 → 151 → 0. For JPEG they were 0 → 0 → 0 and
1 → 34 → 0. There are still colour extrema within the crop, including
those already in the stationary picture.

### Drawn regression

The new 1440 × 960 drawings exercise the textured pass directly. They vary
the light, ground height, tree size, roof, branch spacing and which side
of the frame contains the foreground. In the example below, the left panel
is the drawing, the middle shows round 3 errors in red, and the right shows
the new ones. The round crown and straight wall are now solid. Some tight
spaces at branch crossings and between the crown and ground still close up.

![Cold side light, previous errors and revised errors](20261226-nightscape/cold-8100.png)

Seed 130 reproduced 70,040 wrong pixels without a warning. I used 130–139
for development. After adding the separate colour pass, I reserved
**8100–8139** and **21000–21047** for the final checks at `9133305`.
In the 40 new cold-lit drawings, 0 of 40 previously reached 99%. All 40
now do, averaging 99.774%, minimum 99.654% (8117). All 40 requested a
check because the foreground passed the colour test but failed the light
test. Across these drawings 10,798 threads including 816 dots out of
619,210 border samples became zero out of 554,318. These drawings test the
stationary mask. The short Bayer sequences test development and joining too.

The 48 fresh short sequences (21000–21047) all reached 99%. All 470
frames aligned. The weakest was 21028 at 99.067% with a warning. In the
drawing the trunk and horizon look continuous. There are small coloured
dots on the diagonal twigs. The five lowest scores all came from lit
branches. These drawings show the linear join, before the raw colour pass.

I repeated the original ranges, the round 3 ranges and the two sets I
had checked before adding the colour pass. The table counts both sides
of the border as above. For the small scenes I recovered the mask from
the green channel of each saved error drawing. Its two values are
separated by at least 127 levels before compression. I checked that no
decoded pixel fell in the interval 36–94. In these smaller pictures a
21-bin window covers too much of the tree to use the texture pass.
A single-pixel line can be the whole branch. I kept the original mask
there, including its thin detail.

For every small drawing the dot, thread and border counts were identical
in rounds 3 and 4. Each row gives those shared counts across the range.

| Drawings | At least 99% | Dots | Threads / border | Thread share |
|---|---:|---:|---:|---:|
| Eight original and snow | 8 / 8 | 448 | 2514 / 38795 | 6.48% |
| 120–167 | 47 / 48 | 445 | 20346 / 134241 | 15.16% |
| 4008–4055 | 48 / 48 | 269 | 19324 / 124491 | 15.52% |
| 7200–7247 | 46 / 48 | 498 | 20981 / 131296 | 15.98% |
| 9600–9671 | 72 / 72 | 568 | 29421 / 186263 | 15.80% |
| 12000–12035 | 35 / 36 | 4894 | 26754 / 100859 | 26.53% |
| 15000–15059 | 59 / 60 | 8269 | 44867 / 168531 | 26.62% |
| 18240–18287 | 48 / 48 | 6387 | 34771 / 133259 | 26.09% |
| 21000–21047 | 48 / 48 | 6204 | 34214 / 132559 | 25.81% |
| Controlled ridges | 8 / 12 | 1 | 121 / 13378 | 0.90% |

No random scene fell below 95%. The four controlled 5% ridges still
needed painting and all four triggered the border warning. The first 12 images of the
night sample gave 99.943% overall and 99.677% on the visible far ridge.
On the eight original and snow drawings the largest absolute brightness
error in the band was 0.561%. All eight star widths decreased. Sky noise
fell to 23.3–28.9% and ground noise to 25.3–30.4% of one frame.

In the earlier full-size mask tests, all ten development drawings
(130–139) and all 40 drawings in 6000–6039 reached 99%. Their thread
counts fell from 2720 / 153334 and 11662 / 611510 to 0 / 136920 and
0 / 545094 respectively. The old counts included 219 and 996 dots.

```sh
COLD_FIRST=8100 COLD_COUNT=40 cargo test --release --locked -p timestack-core --lib nightscape::mask::regions::cold -- --nocapture
SHORT_FIRST=21000 SHORT_COUNT=48 cargo test --release --locked -p timestack-core --lib nightscape::varied::short::short_sequences -- --nocapture
```

### Cost and verification

I paired the round 3 and round 4 Studio engines on the same four logical
CPUs with two workers each. Each pair read the original inputs, stacked
both layers and wrote the result and previews. These are sums of elapsed
times per process and the maximum resident size for the seven scenes.

| Engine | Elapsed s | Process CPU s | Peak RSS KiB |
|---|---:|---:|---:|
| Round 3 | 234.04 | 225.97 | 780,228 |
| Round 4 | 233.40 | 228.04 | 779,604 |

Elapsed time changed by −0.3%, CPU time by +0.9% and peak memory by −0.1%.
A separate run of round 4 with five workers took 150.53 s and peaked at
782,776 KiB. Load varied, so the paired results are more useful.

Real scene 4 took 20.53 → 22.55 s (+9.8%) and scene 5 took
25.24 → 25.76 s (+2.0%). Repeating those pairs gave 17.15 → 17.31 s
(+0.9%) and 16.77 → 17.45 s (+4.0%). All repeated masks and decoded JPEG
channels matched their own version exactly. These measurements cover the
seven field sequences on the host. I did not repeat the older 61 MP test.

- `cargo test --workspace --release --locked` passed 172 tests, including
  159 in the core. None were ignored.
- `scripts/test_nightscape.sh` passed. On real scene 5 and the 12-image
  sample the Android JNI entry point and Studio engine agreed at every
  mask pixel and every decoded JPEG channel. This used the host JVM.
- Studio's engine built, `QT_QPA_PLATFORM=offscreen REQUIRE_ENGINE=1 python -m pytest -q`
  passed all 104 tests, and `ruff check .` passed.
- `scripts/build_web.sh`, `scripts/test_web.sh`, both string checks and
  `scripts/licenses.py --check` passed.
- `scripts/build_android.sh debug` built the debug APK. No phone or
  emulator was used.

I inspected only simulated images. The private review set for round 4
contains seven pairs of result and blue overlay, plus two full-size
right-edge crops for each of scenes 4 and 5. Check the fine branches,
tree outline and roofline at full size.

Suggested README wording for this change is “Nightscape keeps dark trees
and buildings sharper under cool lights. When asked, check the border
and use **Correct the sky** to paint over mistakes.”

## Round 3 field tests, 2026-12-29

Seven real sequences, including six with foregrounds, are now available for numerical
checks. The photographs, masks and results were kept private. No private image was viewed.

The release produced straight vertical runs of up to 1,414 pixels. A single cut per
column can enclose an entire open space between branches. In addition, the test for
fine detail above that cut expects a dark branch or a very bright lamp. Stationary
points on the ground can dominate the bright list when the stars barely move.

On the first 12 JPEGs in the web night sample, 87.62% of the whole mask was correct
but only 0.97% of the visible far ridge was ground. There was no warning. I used the
ridge functions in `scripts/demo_frames.py` for the two true boundaries. On the first
36 new development drawings only 12 reached 99%, with seven silent failures below 95%.

### What changed

When a 21-bin patch fits in a small part of the view and the lower part contains
broad, connected texture, start with the stationary stack. Measure local contrast
relative to the surrounding light, cap the response of individual stars, and keep
connected areas of detail. Smooth openings that share the sky's colour can remain
sky. At the edges, compare full-size pixels with the median sky light and mean
colour nearby. This lets a column cross several branches. A smooth area enclosed
by foliage with no clear evidence of sky stays with the ground.

Select bright points for alignment after excluding that foreground and a two-bin
margin. In real scene 3 the first 500 candidates contained no points clear of this
foreground. Using these points alone had led to a fit on the ground. The reference
stars are checked against the other images after the fit, including detections
outside the bright list. A disputed track prompts a border check.

On simpler horizons, keep the original path and look above it for up to two
further ridges. A persistent step scores more than a gradual glow or a short
bright peak. Limit the reward for contrast, charge for sudden changes of height
and penalise crossing moving stars. A weak, coherent step triggers a warning.
Repeated short crossings of a bright colour boundary suggest twigs above gaps.
Check the green samples and colour there. Dark detail against a changing glow
also needs a local drop unless it is very dark or already close to the ridge.

For raw input, keep one byte per pixel of the weakest channel in the middle
exposure. Use it and the weakest channel of the linear stack to fade out false
colour as all three channels clip. A dark stack stays dark when it rejects a
bright transient. The sky keeps its original colour below the transition.
A separate correction on bright raw ground subtracts the alternating component
of a 3 × 3 neighbourhood. The correction vanishes on an ideal straight horizontal
or vertical step. It can soften true fine diagonal detail. Neither correction
runs on JPEG input or in the other stacking modes.

### Final field scores

The supplied scoring program and a second pass with four decimal places
counted all 44 marks. Each entry below gives per-mark agreement in percent
in the supplied order, ground first. No point was excluded because of the
automatic mask. The last column is the longest straight vertical transition
in the entire mask, in pixels. No exemption was needed.

| Real scene | Release | Revised | Vertical, before → after |
|---|---|---|---:|
| 1 | 95.44, 7.39, 100, 12.78, 99.99, 100, 100, 99.95, 0.002 | 100, 100, 100, 100, 98.104, 100, 100, 98.51, 99.33 | 777 → 49 |
| 2 | 93.37, 6.43, 100, 7.35, 100, 100, 100, 100, 0.002 | 100, 99.97, 100, 100, 98.17, 100, 100, 99.05, 99.44 | 1414 → 39 |
| 3 | 100, 99.69, 13.18, 35.53, 99.47, 99.99, 100, 100 | 100, 100, 100, 100, 99.74, 100, 100, 100 | 120 → 20 |
| 4 | 100, 87.77, 95.51, 100, 100, 100 | 100, 100, 98.90, 100, 100, 100 | 242 → 16 |
| 5 | 100, 72.42, 95.66, 100, 100, 100 | 100, 100, 99.00, 100, 100, 100 | 242 → 20 |
| 6 | 100, 57.46, 100, 100, 100 | 100, 99.96, 100, 100, 100 | 56 → 30 |
| 7 | 100 | 100 | 0 → 0 |

All marks exceed 98%, including those with a 95% target. The last two
marks of real scene 6 and every pixel in real scene 7 are sky, exactly.
The fifth and eighth marks of scenes 1 and 2 **got worse**. The fifth
lost up to 1.89 percentage points. Opening gaps and testing the colour at
each edge admits some sky into the foreground. The marks avoid borders.
There is no full ground truth for these photos and no visual assessment
of the joins here. I inspected only the drawings.

I also ran the same detector without a count limit over the whole image,
binning two by two. The middle image is linear sensor RGB. For the finished
pictures I used the actual joined pixels and undid the sRGB transfer curve.
Point counts include false positives on the ground, and the detector's
threshold changes with noise. As a second check I measured median FWHM of
the brightest 200 detections in the top 30% of each image, fixed independently
of every mask. These are different populations, so tiny changes in width are
not necessarily a change in sharpness.

| Real scene | Points, middle / release / revised | FWHM, middle / release / revised | Aligned, release → revised |
|---|---:|---:|---:|
| 1 | 5095 / 5822 / 7582 | 3.92 / 5.64 / 3.85 | 11 → 11 |
| 2 | 2961 / 3980 / 5580 | 4.43 / 4.91 / 4.44 | 14 → 14 |
| 3 | 7214 / 3090 / 12712 | 3.05 / 3.94 / 3.05 | 9 → 9 |
| 4 | 1067 / 2144 / 2225 | 6.17 / 6.19 / 6.19 | 11 → 11 |
| 5 | 1004 / 2042 / 2138 | 6.32 / 6.20 / 6.17 | 13 → 13 |
| 6 | 3410 / 3589 / 6828 | 3.03 / 3.44 / 2.86 | 19 → 28 |
| 7 | 11369 / 19695 / 19695 | 3.07 / 3.16 / 3.16 | 8 → 8 |

Only scenes 1 and 2 requested a border check in the revised set. All seven
finished with both layers.

### Clipping and fine detail

I tested the weakest channel in the linear stationary stack and also the
middle exposure, independently of the mask. Scene 2 had no pixels with all
three channels full in the stack. The middle exposure alone contained 41
fully clipped points. A stack-only check would have missed all of these.

| Input used to select points | All channels at 65535 | All at least 63900 | Largest spread, TIFF | Largest spread, JPEG 100 |
|---|---:|---:|---:|---:|
| Real scene 2, middle | 41 | 44 | 0 | 2 |
| Real scene 3, stationary | 57,921 | 64,735 | 0 | 3 |
| Real scene 3, middle | 62,352 | 66,934 | 0 | 3 |

Spread is the most separated pair of channels on the 0–255 scale at
any of the selected points in the saved file. At the middle-exposure points
in scene 2 the earlier median was (255, 217, 255). In the stationary selection
in scene 3 it was (255, 229, 255). Both medians are now white. A rejected
transient can still be grey. Saturated centres in the drawn lamps and a
clipped test star went white, and the unsaturated coloured test star kept
its previous channels.

**Lossy output matters.** The 16-bit join is neutral before compression.
At the apps' default JPEG quality of 95, compression can move the channels
apart again, especially near edges. The maximum differences in the three
rows above were 13, 18 and 19. I kept the requested JPEG quality. Use TIFF
to preserve exact neutrality.

For the mesh I measured the RMS of (top left − top right − bottom left +
bottom right) / 4 in non-overlapping two-by-two cells on the same 400 × 240
patch in real scene 3. Within three pixels of a linear channel above 62000,
the green RMS was 8.82 in the demosaiced middle frame, 8.00 after stationary
integration and 8.20 after the old rendering. The corresponding signed
averages were −2.33, −2.26 and −2.72. Away from clipping the single-frame
signed average was −0.08. This points to Bayer interpolation at clipped
edges. Neither warping nor the final join is necessary to produce it.

After correction, green RMS was 5.11 and the signed average −0.23. The
camera JPEG measured 2.23 and 0.01. For dotted edges, I also selected
24,375 strong horizontal steps in the lower half of the same stationary
image. I required five adjacent vertical differences two rows apart to
have the same sign and exceed the 99.5th percentile of magnitude. I
measured the change between rows of the centre pixel's difference from
the mean of its left and right neighbours, divided by four. The RGB RMS
fell from (9.02, 8.55, 12.82) to (5.58, 5.13, 6.84). The camera JPEG
measured (1.28, 1.29, 1.34). The tone curves differ, and this test selects
a class of edges without identifying individual lines by eye. **Some mesh
and dotted edges can remain.** I stopped short of blurring more detail.

### New drawings and regression tests

The short runs use 540 × 360 Bayer images, 86–169 candidate stars before
cropping and occlusion, and 3–10 pixels of travel at the optical axis. They add
bright bare twigs, backlit trees with clipped lamps, a bright building under
a glow, moving green light and two or three ridges. A separate 1440 × 960
test exercises the connected texture pass directly. In the small drawings
a texture window would cover too much of a crown, so they exercise the path
and fine detail passes. Another test fills the bright list with foreground
lights and requires a faint sky point to survive.

On development seeds 12000–12035, 35 of 36 reached 99%. The code and the
generator were frozen at `ccfe357` before using **15000–15059**. In the
independent set **59 of 60** reached 99%, median 99.895%, minimum 98.992%.
All 609 frames aligned across 16–35 mm and 6–14 frames per scene. No scene
fell below 95%. The weakest got a warning, as did 26 that reached 99%.
This is a cost of the new checks. The drawings do not measure how often
a serious mistake on a real photograph would pass without warning.

| Subject | At least 99% | Minimum | Warnings |
|---|---:|---:|---:|
| Layered mountains | 20 / 20 | 99.818% | 14 |
| Lit branches | 9 / 10 | 98.992% | 3 |
| Lamps and trees | 10 / 10 | 99.433% | 2 |
| Northern lights | 10 / 10 | 99.818% | 5 |
| Building and glow | 10 / 10 | 99.932% | 3 |

The five lowest scores all came from the bright tree. In the drawings the
trunk stays solid and the open spaces between limbs show sky. I see small
coloured dots on the diagonal twigs, especially at the tips where a twig
is only one sample wide. The green arc remains continuous in 15026. In
15041 the lamp centres are white, with a thin coloured fringe at the edge.
These drawings show linear stack results with a fixed display gain. The
test of clipped lamps separately runs the raw finishing step.

| Drawing | Errors | Wrong out of 194,400 | Agreement | Check |
|---|---|---:|---:|---|
| ![Seed 15044](20261226-nightscape/seed-15044.jpg) | ![Errors for 15044](20261226-nightscape/seed-15044-errors.jpg) | 1,959 | 98.9923% | yes |
| ![Seed 15040](20261226-nightscape/seed-15040.jpg) | ![Errors for 15040](20261226-nightscape/seed-15040-errors.jpg) | 1,928 | 99.0082% | no |
| ![Seed 15032](20261226-nightscape/seed-15032.jpg) | ![Errors for 15032](20261226-nightscape/seed-15032-errors.jpg) | 1,815 | 99.0664% | no |
| ![Seed 15028](20261226-nightscape/seed-15028.jpg) | ![Errors for 15028](20261226-nightscape/seed-15028-errors.jpg) | 1,776 | 99.0864% | yes |
| ![Seed 15052](20261226-nightscape/seed-15052.jpg) | ![Errors for 15052](20261226-nightscape/seed-15052-errors.jpg) | 1,766 | 99.0916% | no |

Across the 20 independent mountain scenes at 10% or 20% contrast, at least
99.75% of the **visible far ridge itself** was ground. In the separate
controlled tests these are lost far-ridge pixels out of the visible total.

| Contrast | Clean, two | Clean, three | Noisy, two | Noisy, three |
|---|---:|---:|---:|---:|
| 20% | 0 / 34,718 | 0 / 29,610 | 13 / 35,480 | 7 / 30,429 |
| 10% | 1 / 39,600 | 2 / 26,977 | 65 / 46,073 | 16 / 17,599 |
| 5% | 39,901 / 39,920 | 29,010 / 29,010 | 46,442 / 46,442 | 28,470 / 28,470 |

**At 5% the far ridge still needs painting.** All four cases gave the
border warning. The method looks for a coherent step across much of the field.
A short, interrupted or very smooth ridge can still be missed.

The original ranges reached 99% in 47/48 (120–167), 48/48 (4008–4055),
46/48 (7200–7247) and 72/72 (9600–9671). The last range now has 15
warnings, up from 11. The eight fixed scenes retained the exact numbers
in the earlier table, including the errors, widths, noise and the worst
absolute band bias of 0.56%.

```sh
SHORT_FIRST=15000 SHORT_COUNT=60 cargo test --release --locked -p timestack-core --lib nightscape::varied::short -- --nocapture
```

### Time and memory

I compared release builds of the Studio engine at the original checkout and
at `ccfe357`. Each run redeveloped every file, stacked both layers, wrote
the editable result, saved a JPEG and made both previews. The same seven
sets and options were used throughout. No frame or previously stacked
layer was reused. The machine was busy.

| Run, seven sequences | Elapsed s | Process CPU s | Peak RSS KiB |
|---|---:|---:|---:|
| Release, five workers | 488.34 | 494.99 | 751,664 |
| Revised, five workers | 416.79 | 413.58 | 781,356 |
| Release, paired | 405.81 | 317.56 | 749,916 |
| Revised, paired | 413.64 | 327.47 | 779,400 |

Load varied so much that I would not infer a speedup from the first two
rows. In the paired run I launched both builds together on the same four
logical CPUs, two Rayon workers apiece, and waited for both before each
next scene. The totals are the sums of individual process times. Elapsed
time rose 1.9%, CPU time 3.1%, and peak RSS 3.9%. Keeping the middle
exposure's clipping information costs one extra byte per pixel.

| Real scene | Release s | Revised s |
|---|---:|---:|
| 1 | 29.83 | 30.10 |
| 2 | 36.39 | 35.05 |
| 3 | 44.86 | 43.16 |
| 4 | 56.51 | 53.88 |
| 5 | 60.66 | 59.56 |
| 6 | 105.41 | 120.13 |
| 7 | 72.16 | 71.78 |

**Real scene 6 exceeded 10% in one pair.** It now resamples all 28
frames, up from 19. The first paired run took 14.0% longer. A separate
repeat took 75.79 → 82.59 s, up 9.0%. Process CPU for that scene rose
20.2% and 14.4% respectively. The 10% time budget held for the complete
set. It is not a guarantee for a sequence where more frames can be aligned.
The older 61 MP numbers below were measured before this round.

### Checks on the field revision

- `cargo test --workspace --release --locked` passed 169 tests, including
  156 in the core. No tests were ignored.
- `scripts/test_nightscape.sh` passed on the host JVM. I also ran the Android
  JNI entry point and the Studio engine on the 12-image web sample and real
  scene 3. Both comparisons gave zero differing mask pixels and a maximum
  absolute decoded JPEG channel difference of zero.
- `scripts/build_android.sh debug` built the debug APK. No phone or emulator
  was used. The JNI comparison does not test device memory or the Android UI.
- In `desktop/`, `python scripts/build_engine.py` succeeded,
  `QT_QPA_PLATFORM=offscreen REQUIRE_ENGINE=1 python -m pytest -q` passed
  all 104 tests and `ruff check .` passed.
- `scripts/build_web.sh` and `scripts/test_web.sh` passed. Both runs of
  `scripts/check_strings.py` (default and `web/res`) and
  `scripts/licenses.py --check` passed.

The private review set contains seven side-by-side previews and three
one-to-one crops with a blue sky overlay beside the result. Review the
finest gaps and clipped edges at full size. Further testing needs a real
sequence with several faint mountains and a long run behind thin branches.
No accounts are needed.

### Suggested README text

Nightscape is experimental. It now keeps more stars sharp between branches
and follows distant ridges more closely. Check the border, especially where
a faint ridge blends into the sky. Use **Correct the sky** to paint over
mistakes without stacking again. Save a 16-bit TIFF to keep clipped lights
neutral.

## Earlier development and release notes

The following sections record the earlier measurements, known issues and merge
notes for the release. The field results above supersede the earlier limitations.

### Original design

Android and Timelapse Studio share the implementation in `core/src/nightscape/`. The apps read
one raw file at a time. Two finished layers and a mask allow quick corrections. The web app is
unchanged. The older example still accepts a mask file for manual comparisons. The existing
tripod stack modes keep their previous processing paths.

### Failures found in review

The first mask covered only 67.68% of the real star frames. One pair of adjacent columns
differed in sky coverage by 6,289 of 6,336 rows. In the rest of the sky the stationary stack
removed stars. My first comparison sampled stars inside the estimated sky. That excluded the
failure, so the numbers from that comparison are withdrawn. The new check runs on the whole
finished JPEG and the middle exposure developed and encoded with the same settings. Only after
detection does it consult the mask to audit matched star positions.

Adding 45 pixels of snow to the ridge reproduced all four reported errors (34,417, 32,876,
38,998 and 35,295 wrong pixels). A second edge within the ground could win simply because the
snow was brighter than the sky. All four snow cases now run alongside the original four.

### First checks

The original core suite and a TIFF round trip passed. The first drawn skies showed two problems.
On small frames, brightness changes across a cloud dominated the star detector's noise estimate.
Measuring it in smaller tiles let all four sets line up. Following only the largest drop in light
put a whole patch of visible sky below a twig. The first fix checked whether the darker side
stayed dark. The snow test showed why that rule needed to change.

### Mask and join

The stationary clipped mean gives the edge detail. On up to six small copies we compare each
place with the middle frame, both as taken and moved by the matching stars. We subtract the
mean three bins away in four directions to remove gradual changes in light, then average
the votes. A one-bin radius missed the surface texture of all four development cliffs.
The 500 brightest detections still determine the transforms. We search the full list of
detections for tracks, because the brightest stars can cluster in part of the frame.
A track supports sky in its column and nearby columns. Stationary lights and accidental
matches along rough edges need to be distinguished from actual motion.

A path across the upright view scores the regions above and below each possible cut. Persistent
steps in either direction and changes of colour support a boundary. A change that quickly
reverses may be a twig, so we compare the regions farther away too. A tall vertical cut costs
more wherever the image has no corresponding edge. This removed the wall on the real frames.
The path can reach the top or bottom. A reflection can briefly follow a star near the horizon.
We reduce the cost of crossing such a track at a strong stationary boundary. A street lamp
can be as small as a star. Its core stays bright in the same place across the sampled frames.

The path can bridge a narrow gap between foreground objects. If the sky colour and light
continue through thin obstructions, follow them down to the next stationary edge. Stop at
a continuous change in either direction. A neighbouring column must support the new cut.
Without that check a mixed pixel beside the hut opened a slit through 42 pixels of snow.
A full-size pass searches for the local edge,
separates dark twigs from the gaps between them and protects matched centres. Uncertain
borders keep both layers and the brush. When track coverage is sparse, the evidence conflicts
or a substantial area lacks support, the result says “Check the border between sky and ground.”

The second pass over the files rejects a warped sample if its cubic footprint
or a one-pixel margin touches ground. The reference needs no interpolation and can be the only
view through a slit. This rule also applies to the part of the sky layer hidden by the automatic
mask. An earlier version could include a shifted ridge there when the user painted over a gap.
We estimate the broad change in glow against the middle frame from median
brightness ratios in tiles. This reduced the error in cloudy sky from 43–46% to 28–29% of one
frame's error. No broad feather across the skyline.

#### Drawn scenes

Run `cargo test --release --locked -p timestack-core --lib nightscape::scenes -- --nocapture`.
Set NIGHTSCAPE_DRAWINGS to an existing directory to inspect the drawn pictures and error maps.
Each has 408,000 pixels, including 1,383 branch pixels. Every frame matched. The masks agreed
with at least 99.97% of the pixels, and every error was within three pixels of the boundary.
The bands are the five pixels on each side including the branches.
Bias is the signed difference of total white-balanced linear light against the
noise-free middle image through the same Bayer filters and demosaic. Noise is green RMS error
against that image in two patches relative to one exposure. Width is the star detector's median
FWHM in the upper sky, in pixels. The populations of detected stars can differ.

| Lens and sky | Frames | Wrong | Branches missed | Bias sky / ground | Width single / stack | Noise sky / ground |
|---|---:|---:|---:|---|---|---|
| 14 mm thin cloud | 12 | 73 | 5 | −0.08% / +0.46% | 3.05 / 2.78 | 0.280 / 0.297 |
| 35 mm thin cloud | 12 | 75 | 5 | −0.31% / +0.45% | 2.86 / 2.67 | 0.288 / 0.304 |
| 14 mm moonlight | 16 | 108 | 7 | +0.02% / +0.56% | 4.04 / 3.02 | 0.233 / 0.253 |
| 35 mm moonlight | 16 | 94 | 7 | −0.06% / +0.56% | 3.79 / 3.12 | 0.239 / 0.256 |
| 14 mm thin cloud, snow | 12 | 78 | 5 | −0.02% / +0.09% | 3.05 / 2.79 | 0.280 / 0.288 |
| 35 mm thin cloud, snow | 12 | 82 | 5 | −0.23% / +0.09% | 2.86 / 2.64 | 0.289 / 0.297 |
| 14 mm moonlight, snow | 16 | 73 | 7 | +0.04% / +0.09% | 4.04 / 3.03 | 0.233 / 0.255 |
| 35 mm moonlight, snow | 16 | 77 | 7 | −0.03% / +0.09% | 3.81 / 3.14 | 0.239 / 0.256 |

Compared with the first version, the original four error counts went from 70, 80, 62 and
63 to 73, 75, 108 and 94. The broader search for either edge direction cost some accuracy
on the moonlit dark ridge. The same number of fine branches was missed.

The drawn ridge looks single and the window stays bright. There are small coloured specks along
the finest diagonal branches. These scenes informed the thresholds. A bright skyline, moving
leaves, or foreground and sky of the same colour and brightness may need painting.

### Separate scenes

The initial development range was 120–167. The first independent range was 4008–4055.
On the frozen version at `ceb01ce`, 46 of 48 pictures reached 99%. The median agreement was
99.66%. Six pictures carried the warning, including the only one below 95%. Seed 4023 (lake)
scored 90.22%. The path went below part of the shore and included a block of reflected stars.
Seed 4055 (lit buildings) scored 98.85%. It lost a strip of sky beside a roof. Inspection of
seed 4027 also showed several street lamps drawn out into short streaks. The numbers passed
the target, but these defects prompted another revision. I then treated 4008–4055 as development
data and reserved **7200–7247** for the next independent evaluation.

On retesting after the change, the lake had 40 wrong pixels (99.98%). A few false matches
remain on the water. The lamps in 4027 look round, although the gap between a tree and a
building is still cut off. These retests do not count towards the independent score.

On `8cb87d5`, seeds 7200–7247 missed the target by one scene. **43 of 48** reached 99%.
The median was 99.71%. Eight carried the warning. None fell below 95%. The five lowest
scores were 7210 (sand, 96.84%), 7226 (cliff, 98.61%), 7223 and 7247 (town, 98.68% and
98.69%) and 7232 (forest, 98.90%). All five error maps showed sky cut off between adjacent
objects. Only 7226 had a warning. This led to the gap check above. These scenes became
development data too. Retesting gave 46 of 48. A smaller area between branches in 7210
and a strip beside a roof in 7247 still fell short, at 98.16% and 98.88%. Neither showed
the warning. The next independent range was reserved as **9600–9671**.

Each block of twelve contains sky alone, a corner, a cliff, a lake with mirrored star motion, snow,
rock, grass, a town, a group of trees, ground matching the sky in green at the ridge, sand and
lit buildings. The equal-level case retains a colour difference. The generator varies the
ridge, tree sizes, lights, sky glow, haze, clouds, moonlight, lens, count and camera orientation.
It draws through a Bayer mosaic with noise and compares every pixel of the upright result at
540 × 360 against the known layout. The truth uses its own orientation mapping. The eight
fixed scenes above also test hot pixels and trails from a satellite and a plane.

```bash
mkdir -p output/drawn
NIGHTSCAPE_FIRST=9600 NIGHTSCAPE_COUNT=72 NIGHTSCAPE_DRAWINGS="$PWD/output/drawn" \
  cargo test --release --locked -p timestack-core --lib nightscape::varied -- --nocapture
```

#### Independent evaluation

The mask and generator were frozen at `0caf471` before running 9600–9671. **72 of 72
reached 99%**. The median was 99.713%, the mean 99.723% and the lowest 99.114%.
The scenes spanned 14–50 mm and 5–30 exposures. All 1,212 frames aligned and none
of the scenes fell back to the ground stack. All six sky-only pictures had zero errors.
The worst corner had 88 errors, the worst cliff 1,012 and the worst lake 19, each out
of 194,400 pixels. Eleven pictures carried the border warning. All scored above 99%,
so this run shows that the warning can be conservative. It had no case below 95% to
test sensitivity. The earlier failed lake did trigger it.

The scenes are new draws from one generator. They share the same kinds of geometry and
sensor noise. They cannot establish a success rate for real photos. The join brightness,
width and noise tests use the separate eight fixed scenes above.

I inspected the drawings and their error maps. In 9602 the cliff retains the same texture
up to the top, and in 9604 the pale strip of snow has a single edge against the sky. In
9608 I can see stars through the branches, with flecks of colour on the thinnest twigs.
The lake in 9603 has only faint traces of the reflections. The stationary stack suppresses
moving points on water. It does not reconstruct the reflections as sharp stars.

#### Five lowest scores

Green marks correctly assigned sky and black marks correctly assigned ground. Pink marks
sky lost to the ground, orange marks ground used as sky. The error maps are JPEGs for
display. Counts come from the full binary mask before encoding.

| Drawn result | Error map | What I see |
|---|---|---|
| ![Town and trees](20261226-nightscape/seed-9671.jpg) | ![Gaps beside the lamps](20261226-nightscape/seed-9671-errors.jpg) | **9671 · 99.114%** · 1,722 wrong. The lamp beside the fourth house almost touches the wall. The mask closes that narrow gap and cuts across a few branches. |
| ![Houses on rough slopes](20261226-nightscape/seed-9659.jpg) | ![Errors along walls](20261226-nightscape/seed-9659-errors.jpg) | **9659 · 99.252%** · 1,454 wrong. The edges of the bright buildings extend into the sky by a few pixels. Small dips in the rough ridge are filled in. The warning appeared here. |
| ![Town on a low ridge](20261226-nightscape/seed-9647.jpg) | ![Thin strips around houses](20261226-nightscape/seed-9647-errors.jpg) | **9647 · 99.317%** · 1,327 wrong. Thin strips of sky beside vertical walls disappear, especially on the left. The lamps remain round and the windows stay separate. |
| ![Pale sand under stars](20261226-nightscape/seed-9610.jpg) | ![Errors on a jagged skyline](20261226-nightscape/seed-9610-errors.jpg) | **9610 · 99.344%** · 1,275 wrong. The cut misses small teeth and notches in the uneven sand ridge. Both kinds of error are scattered along its length. |
| ![Moonlit rock](20261226-nightscape/seed-9653.jpg) | ![Errors along two peaks](20261226-nightscape/seed-9653-errors.jpg) | **9653 · 99.380%** · 1,205 wrong. The rock texture stays sharp. The cut smooths over fine dips on both hills, leaving tiny coloured fringes. |

#### A faint second ridge (2026-12-29)

While testing Android 1.2.0, 12 photos of the web app's simulated night (two ridges, the far one nearly as bright as
the sky above it) were cut along the near ridge. The far ridge was counted as sky, so it came out blurred,
and there was no warning. Android and Studio made the same picture. Painting it as ground with five rough
strokes, as **Correct the sky** does, brought it back sharp. After the field changes, agreement on this same sample rose to
99.943% overall, 99.677% on the visible far ridge and 99.976% on the sky. The warning appeared.

### Rendering and Studio

Nightscape is a still picture. Raw files use the camera white balance and colour matrix. Aim
for 4.4% linear green in the sky, limiting exposure gain to 0.5–64. JPEGs use their existing
exposure and are converted to linear sRGB first. TIFF and JPEG use the first file's shooting
details where readable, including raw files built like TIFF. A half-pixel offset from a test
star of peak 30,000 yielded 28,988 with cubic interpolation and 26,154 with bilinear.

In Studio select Nightscape, then Correct the sky on the finished picture. Blue marks sky.
Paint either layer, zoom for fine work and undo whole strokes. Save a copy keeps the original.
The automatic mask is immutable. Only the two display-ready 16-bit layers, mask and details
are needed for another join. Painting cannot recover observations already excluded from a stack.
Where the mask hid every other view, painting sky shows just the middle photo, with more noise.
Layers last for the window.

The CLI accepts `--stack nightscape` too. A folder with raw files uses those in preference to
JPEGs for this kind. Studio now ships the existing rawler decoder and its licence notice.

### Android

Under Stack, choose raw files or JPEGs directly. The picker accepts ARW and DNG files even
from providers using generic file types. Folders with both formats keep the existing JPEG
behaviour. Select the raw files directly on such cards. Pick JPEG or TIFF and tap Stack. The existing
foreground service copies the selected streams to private cache because a provider may only
read forwards. It removes each copy after development, checks free space, and reports photos
and strip progress with the reference thumbnail when available. Cancel stops between reads,
photos or strips. An interruption restarts this kind from the beginning.

Tap **Correct the sky** on a result. Blue marks sky. Paint with one finger, move or zoom with
two. Sky and Ground change the brush, the slider changes its size and Undo removes a stroke.
**Save a copy** puts another picture in the gallery. To limit storage, only the latest editable
nightscape or correction keeps its layers, about 783 MB at this size. Android may clear them.
The original picture remains in the gallery.

The name in English is Nightscape. The other names are 星野 (both Chinese versions), 星景,
별 풍경, Paisaje nocturno, Paisagem noturna, Paysage nocturne, Nachtlandschaft and Ночной пейзаж.
The drawing has two firs and a lit cabin so it is distinct from Average.

Both apps save the stationary picture with an explanation if only two photos are supplied,
there are too few stars, the lower view appears to have shifted, or too few star fields match
(possible cloud cover). The latter is a guess about clouds. The motion check looks for lower
edges that fit far better after a small shift. It can miss large moves or a plain foreground.
A ground-only result after a bump may itself be blurred. Choose a steady subset and retry.

### Measurements on the computer

The prepared files are linear RGB at six bytes per pixel, about 7.23 GB for 20 inputs at the
tested size (9,504 × 6,336). The temporary area must also accommodate the files Android copies. The hot pixel
search decodes up to five photos one at a time. The integration pass chooses a multiple of the
bin height within 240 MiB for all strips and keeps a separate pool of up to 128 MiB of source
bands, or one band for a larger rotation. Reusing the buffers cut peak resident memory on
20 inputs from 1,846,876 to 1,240,944 KiB. These are host measurements. Memory on a phone,
especially for other types of sensor, is still unmeasured.

Run the whole-picture check on a raw sequence with the following command. The output folder
retains a full-size JPEG. The checker reports counts across the sensor and by thirds, and
verifies the positions matched across every exposure using the original bright list and
again without the limit.

```bash
cargo run --release --locked -p timestack-core --example nightscape -- --check-join --out output/check *.ARW
```

#### Three real star frames

The three-input check passed before the twenty-input check did. Repeating the three inputs
exposed a second wall with 91.03% sky and a change of 6,311 rows. The last two of 24 equal
vertical strips had no supporting tracks in the limited list. In one of those strips only
11 bins had a strong fixed edge. The comparison of absolute brightness was nevertheless
voting for ground across most of it. One of 12,842 matches from the unlimited check was
outside the mask. This led to the detail comparison and removal of the detection limit.

Both JPEGs used the middle frame’s colour conversion, the same exposure gain, and quality
95. I inverted the sRGB curve on green, binned 2 × 2 and ran the same star detector with its
usual five-sigma threshold and no count limit. Detections can include false positives. Reducing
noise also changes the threshold, so this is not a census of physical stars.

| Image | Left third | Centre | Right third | Whole picture | Median width |
|---|---:|---:|---:|---:|---:|
| Middle exposure of 3 | 5,784 | 10,126 | 3,520 | 19,430 | 4.281 px |
| Finished JPEG, 3 | 6,906 | 14,285 | 5,465 | 26,656 | 4.242 px |
| Middle exposure of 20 | 5,784 | 10,043 | 3,536 | 19,363 | 4.295 px |
| Finished JPEG, 20 | 7,193 | 14,854 | 6,570 | 28,617 | 4.282 px |

The new mask covers **99.7649%**. The largest change in sky coverage from one column to
the next is 244 rows. The wall is gone. Of the 234 bright stars matched within two pixels in
all three inputs, all were sky. Repeating the check with the same transforms and **no limit**
on the number of raw detections found 13,372 matches in every frame, all inside the mask.
With the same three files repeated in order to 20, **99.7636%** was sky and the largest
change was 245 rows. All 215 bright matches and all 12,842 unlimited matches were inside.
The middle exposure is the same input but the hot pixel search samples a different set.
Neither run triggered the border warning. These checks used the release profile with link-time
optimisation off. The Studio timings below use the ordinary release build.

To check the finished picture for the wall, I split it into 24 equal vertical strips.
I took the 100 brightest unsaturated local maxima in each strip of the same single exposure
and measured their contrast in both results. Across the two strips on either side of the
reported wall, the median fractions of the original contrast were 1.26 and 0.08 before the
fix, 1.25 and 1.24 with three inputs now, and 1.32 and 1.24 with 20 inputs. The largest
drop between any two strips went from 1.18 to 0.14 and 0.20 respectively. A fraction above
one means a peak stood out more against its local background.

I also checked the reported upper-right problem area numerically in a window 4% of the
picture width and height around it. Of the ten brightest unsaturated local maxima in the
single exposure, two retained half their contrast in the old JPEG and seven in the new one.
Median retained contrast rose from 22% to 74%. This uses the maximum within one pixel over
the local 13 × 13 median in linear green. Some peaks still lose contrast. The three photos
do not establish how well a real skyline joins. No private image was viewed.

#### Twenty full-size photos

The Studio engine at `0caf471` ran on the three local raw files repeated to 20. All 20
matched both times. The computer was shared, with no build or test running alongside
in this checkout. I could not arrange an exclusively idle computer. Times below are
seconds from launch through each stage, with a separate edit after the JPEG. Peak
resident memory across both runs was **1,286 MB**.

| Run | Photos ready | Ground ready | Both stacks | JPEG and preview | CPU seconds to JPEG | Edited TIFF |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 8.93 | 11.09 | 23.90 | 25.66 | 114.34 | 1.15 |
| 2 | 9.93 | 12.76 | 27.66 | 29.53 | 116.79 | 1.46 |

These are warm local files. Repeating three photos tests the full amount of development,
resampling and disk work, with less variety in star motion and noise than 20 distinct photos.
The times exclude importing files from a camera or a phone's document provider.
Before review, the same test took 48.17 and 32.70 seconds, with 1,270 MB peak memory.
The lower elapsed times here do not establish a speedup. Other work on the computer
varied between runs. CPU time increased from 101.69 and 100.21 seconds. The new mask
tracks fainter stars and the join processes substantially more of the picture as sky.
The per-frame star lists also use more memory in very crowded fields. The measurements
cover the tested sensor and sequence length.

Earlier measurements on the shared machine varied widely. Twenty frames took 157.88 s in
the first version, 87.03 s after reading strips directly into the RGB buffers, and 96.21 s
with the smaller memory footprint during other builds. After those builds, two repeats took
50.95 and 50.67 s, including the JPEG, with corrected TIFFs in 2.59 and 1.64 s. Those runs
preceded the last change to visibility below the automatic horizon.

#### Repeating the timing

Build the Studio engine, then run from the root on Linux or macOS with local copies on fast storage.
Choose an output folder with room for the work area, two results and a preview per run.

```bash
(cd desktop && python3 scripts/build_engine.py)
scripts/bench_nightscape.py --photos *.ARW --count 20 --runs 2 --out output/nightscape
```

The timing includes hot pixels, development, matching, both stacks, mask, display colour,
writing the layers and saving the JPEG and preview. Editing and saving a full-size TIFF from
the layers is timed separately. The test repeats the input list and does no deduplication.

### Checks

- `cargo test --workspace --release --locked` passed 149 tests across the core (138), Studio
  engine (2), JNI (3) and web bindings (6). The drawn tests also check the ground fallback and
  the visibility of stars when correcting a gap in the skyline.
- `scripts/build_android.sh debug` built an arm64 debug APK. `python3 scripts/check_strings.py`
  passed for all ten languages (217 entries each), as did the check with `web/res` (26 each)
  and `python3 scripts/licenses.py --check`.
- `scripts/build_web.sh` and `scripts/test_web.sh` with the web environment passed all 49 checks.
  Nightscape is available for JPEGs in the two native apps. The web build has no Nightscape UI.
- `scripts/test_nightscape.sh` built the JNI library for a host JVM. A drawn JPEG sequence
  passed checks for progress, cancellation during integration, removal of input files before editing,
  both brush colours, undo and TIFF output.
- In `desktop/`, build with `python scripts/build_engine.py`. The offscreen suite
  (`QT_QPA_PLATFORM=offscreen REQUIRE_ENGINE=1 python -m pytest -q`) passed all 101 tests,
  including the brush, saving an edited copy from the Stack window, and rejoining with the
  source files removed. `ruff check .` passed. A separate `--stack nightscape --tiff` run on
  ten drawn JPEGs produced a TIFF with 16 bits per channel and a Nightscape description.
- Two additional runs used drawn stars in the upper part of the picture and an otherwise
  featureless view, with the same background level from top to bottom. Studio displayed
  the border sentence in the result notes and saved a 16-bit correction after removal of
  the inputs. The host JNI test with this kind of drawing returned `check_border: true`
  and passed the same cancellation, brush and undo assertions.
- No phone, Android UI, Android document provider, Windows or macOS run. No native speaker
  review of the ten language versions. No account is needed.

### Picker merge notes, now superseded

The direct picker accepts ARW and DNG and checks file types before continuing. The release now
includes raw HDR. Both kinds use the same file selection and
MIME fallback. Nightscape keeps JPEG and TIFF output. No changes were made to HDR processing.

### Suggested release text

**Change log**

Nightscape keeps stars as points and the ground sharp in tripod shots. Android and Timelapse
Studio can stack raw files or JPEGs, correct the sky with a brush and save a new JPEG or 16-bit
TIFF without stacking again. If the border is uncertain, the result asks you to check it.

**README and guide**

For a quieter night sky, shoot 10 to 30 photos on a tripod at one exposure. Use a shutter speed
that keeps stars round. In Stack, choose the photos and select Nightscape. On Android you can
pick ARW and DNG files directly. Check the gaps between branches and buildings, then use
Correct the sky to paint over any mistakes. Keep plenty of space free for temporary files.
Nightscape makes a still picture only.

**Building**

Use the existing Studio build command. The new checks need a JDK for the host JNI test and
local photos for the optional timing script. The temporary area used by the timing script is
inside its output directory. Both the full-size results and the preview stay there.
