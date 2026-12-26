# Nightscape

2026-12-26

Work in progress. No real nightscape has been tried. The three available raw files show stars
and can check speed, memory and star alignment only. We need consecutive tripod exposures with
ground, unchanged framing and exposure, ideally 10–30 each at 14 and 35 mm. Please include a dark
ridge, a tree against the sky, windows, haze, moonlight and some low stars passing behind the ridge.

The plan is to develop one raw at a time, compare still and moving detail, find the silhouette
on the stationary stack and exclude obscured views before averaging the sky. Keep two finished
layers and the mask for quick corrections. Check against drawn scenes with known light and geometry.

## First checks

The original core suite and a TIFF round trip passed. The first drawn skies showed two problems.
On small frames, brightness changes across a cloud dominated the star detector's noise estimate.
Measuring it in smaller tiles let all four sets line up. Following only the largest drop in light
could put a whole patch of visible sky below a twig. The path now checks that the darker side
stays dark, and a second pass tests individual pixels around branches. Refinement is in progress.

## Mask and join

The stationary clipped mean gives the edge detail. On up to six small copies we compare each
place with the middle frame, both as taken and moved by the matching stars. A path across the
upright view favours a persistent drop in brightness and puts moving detail above still detail.
A local estimate of the sky at each height lets a second pass separate twigs from the light
between them. Lit windows below the roof stay on the ground.

At sky pixels the second pass over the files rejects a warped sample if its cubic footprint
or a one-pixel margin touches ground. The reference needs no interpolation and can be the only
view through a slit. We estimate the broad change in glow against the middle frame from median
brightness ratios in tiles. This reduced the error in cloudy sky from 43–46% to 28–29% of one
frame's error. No broad feather across the skyline.

### Drawn scenes

Run `cargo test --release --locked -p timestack-core --lib nightscape::scenes -- --nocapture`.
Set NIGHTSCAPE_DRAWINGS to an existing directory to inspect the drawn pictures and error maps.
Each has 408,000 pixels, including 1,383 branch pixels. Every frame matched and every mask error
was within three pixels of the boundary. The bands are the five pixels on each side including
the branches. Bias is the signed difference of total white-balanced linear light against the
noise-free middle image through the same Bayer filters and demosaic. Noise is green RMS error
against that image in two patches relative to one exposure. Width is the star detector's median
FWHM in the upper sky, in pixels. The populations of detected stars can differ.

| Lens and sky | Frames | Wrong | Branches missed | Bias sky / ground | Width single / stack | Noise sky / ground |
|---|---:|---:|---:|---|---|---|
| 14 mm thin cloud | 12 | 70 | 5 | −0.17% / +0.46% | 3.05 / 2.78 | 0.280 / 0.297 |
| 35 mm thin cloud | 12 | 80 | 5 | −0.34% / +0.45% | 2.86 / 2.64 | 0.289 / 0.304 |
| 14 mm moonlight | 16 | 62 | 7 | +0.02% / +0.56% | 4.04 / 3.02 | 0.233 / 0.253 |
| 35 mm moonlight | 16 | 63 | 7 | −0.06% / +0.56% | 3.79 / 3.11 | 0.239 / 0.256 |

The drawn ridge looks single and the window stays bright. There are small coloured specks along
the finest diagonal branches. These scenes informed the thresholds. A bright skyline, moving
leaves, or foreground and sky of the same colour and brightness may need painting.
