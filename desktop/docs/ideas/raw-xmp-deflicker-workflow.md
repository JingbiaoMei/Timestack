# Idea: deflicker raw files with per-frame exposure offsets in the raw editor

> **STATUS: PLANNED, reserved for the all-in-one photo studio's automatic workflow** (marked 2026-12-10).
> Not part of Timelapse Studio 0.x. Timelapse Studio's curve fitting (`engine.fit_target`) is the part
> to reuse.
>
> **Revised 2026-12-11** with eight corrections from the photo studio's research (PhotoHub report
> *AI photo video platform survey*, section "Timelapse Studio's raw-XMP deflicker plan survives with eight
> corrections"). The corrections are tagged **[C1]**–**[C8]** below.
>
> **Raw editor: leaving Lightroom (decided by the user, 2026-12-11).** The user is moving from Lightroom
> Classic to an open-source editor, with RAWmakase on a three-month trial for new shoots (darktable and
> ART as fallbacks; PhotoHub decision record *2026-12-11-leave-lightroom-for-open-source*). This plan
> stays written against an editor-neutral **exposure-offset writer**. Lightroom Classic remains the
> first backend, but as the **reference baseline** for E11 and for the sequences already edited in it,
> not as the long-term target.
>
> **Raw-editor research, 2026-12-11: recommended, pending the user's decision and experiments.** The
> PhotoHub report *Lightroom replacement raw editors* recommends "render, migrate, then earn the exit":
> Lightroom Classic stays the master editor until tests on the user's own files pass, and RAWmakase
> would be the first non-Adobe engine, with darktable 5.6 as the mature fallback. For this plan it
> recommends four writer backends in a fixed order (see [Backends](#backends)), an ARW 6.0 fallback for
> the `rawpy` measurement, and classical rather than AI noise reduction for sequences. Experiment E11
> (in the test plan) decides the default engine without Lightroom. None of this is decided.
>
> **Lens correction is a hard requirement (decided by the user, 2026-12-11).** Any raw editor used
> instead of or beside Lightroom must apply lens profiles automatically, in its headless render too.
> In the user's words: "it has to support lens profile otherwise the image distortion is very poor."
> (PhotoHub decision record *2026-12-11-raw-editor-lens-correction-requirement*.) How this changes the
> backends below is a recommendation, pending the user's decision and experiments: see
> [Lens correction gate](#lens-correction-gate).

## Why

Timelapse Studio corrects the **exported 8-bit JPEGs**, after the raw editor's tone curve. That works and
is fast, but:

- a correction of more than a few tenths of an EV on gamma-encoded 8-bit data loses precision, and
  highlights that were clipped in the export can't come back;
- every edit in the raw editor means re-exporting and re-correcting.

Raw shooters (here: Sony ARW next to the Lightroom exports) can instead apply the correction **in the raw
editor, on the raw data**, as a per-frame exposure offset. The export then comes out already
deflickered, with the full raw dynamic range. LRTimelapse built its business on this workflow.

## Workflow

1. **Snapshot the current develop settings** through the writer's `read()`. For Lightroom that means the
   plugin, or *Save Metadata to Files* on the XMP path (see below).
2. **Measure brightness per frame, inside the crop the editor will export [C7]**, best first:
   - (a) a fast raw decode: `rawpy` with `half_size=True`, `gamma=(1, 1)`, `no_auto_bright=True`,
     `output_bps=16`. This is **linear** light, so EV differences are exact: `log2(target / measured)`.
     It ignores the editor's adjustments, which is fine when the same develop settings apply to all
     frames. It fails on ARW 6.0 lossy files; see [ARW 6.0 fallback](#arw-60-fallback-for-the-rawpy-measurement);
   - (b) previews rendered by the editor (Lightroom: the plugin's `requestJpegThumbnail`, or exports).
     These include the edits, but they are gamma / tone-curve encoded, so the EV conversion is
     approximate (see step 4);
   - (c) the JPEG preview embedded in the ARW (`rawpy.extract_thumb()`). Very fast, but it shows the
     camera's rendering.

   The crop comes from the writer's `read()`. In Lightroom it is `CropTop`, `CropLeft`, `CropBottom`,
   `CropRight` (normalised 0–1) and `CropAngle`, applied when `HasCrop` is true. Check the coordinate
   frame (sensor or oriented image, and how the angle is applied) on a test file before relying on it.
   Measuring the whole frame lets framing changes bias the brightness.
3. **Fit the target curve.** Use the same algorithm and GUI as Timelapse Studio (smoothness, trend,
   monotonic, outliers, anchors).
4. **Turn the correction into exposure offsets** per frame: `delta_ev = log2(target_lin / measured_lin)`.
   With measurement (b), iterate instead: write, render previews, re-measure, refine. Lightroom's
   Exposure slider is not a pure linear gain (it rolls off highlights), so 2–3 passes converge. This is
   LRTimelapse's "visual deflicker" multi-pass approach. RAWmakase places Exposure the way Camera Raw
   does, so it needs the same loop. darktable and vkdt apply exposure as a linear gain in a
   scene-referred pipeline, so one pass should converge; that is an inference from their design, and
   E11 tests it.
5. **Write the new exposure values** through the writer, then `verify()` that they are in place.
6. **Export the final frames** from the editor. They come out already deflickered.
7. **Render the video**: Timelapse Studio with strength 0 % (or a light residual pass), or the photo
   studio's own encoder.

## The exposure-offset writer

Each raw editor is a backend behind one small interface. A Python sketch:

```python
class ExposureOffsetWriter(Protocol):
    name: str

    def check(self, frames: list[Path]) -> list[Problem]:
        """Preconditions: editor reachable, process version, sidecar state, pick-flag warnings."""

    def read(self, frames: list[Path]) -> dict[Path, FrameState]:
        """Current exposure (EV), export crop and angle, process version."""

    def write(self, exposure: dict[Path, float]) -> Receipt:
        """Set absolute exposure values; keep everything needed for undo."""

    def verify(self, receipt: Receipt) -> list[Path]:
        """Frames whose value is no longer what was written."""

    def undo(self, receipt: Receipt) -> None: ...

    def render_previews(self, frames: list[Path], size: int) -> dict[Path, Image]:
        """Optional: editor-rendered previews for the multi-pass loop."""
```

The measurement, the fit and the GUI stay the same for every backend. Only `read`, `write`, `verify`,
`undo` and the optional preview rendering change.

### Backends

**Recommended, pending the user's decision and experiments** (PhotoHub report *Lightroom replacement
raw editors*, section "Timelapse Studio should implement four backends, in this order"). The protocol
above needs no change.

The writer is **crs-first, with adapters**. The target is computed once, as `Exposure2012` plus a delta.
Lightroom and RAWmakase consume that value directly; ART / RawTherapee and vkdt receive translations of
it.
Holy-grail keyframes work the same way: they are crs recipes (`Temperature`, `Tint`, `Shadows2012`,
`Highlights2012`, crop), which Lightroom and RAWmakase read natively and every other engine needs
remapped. Holy-grail parity outside Adobe is therefore realistic first in RAWmakase.

| Order | Backend | Channel | Why in this position | Before relying on it |
|---|---|---|---|---|
| Order | Backend | Channel | Why in this position | Before relying on it |
|---|---|---|---|---|
| 1 | **Lightroom Classic** (reference) | Plugin `applyDevelopSettings`; crs XMP fallback with C1–C8 (details below) | The user's current editor; covers every sequence shot so far; the baseline in E11. Lens gate: pass | A round trip through the plugin bridge |
| 2 | **RAWmakase** (MIT) | Headless job with a shared crs XMP plus a per-frame `exposure` value, or per-frame crs XMP from the same writer | Reuses the crs writer; keyframes need no remapping; decodes ARW 6.0; writes no sidecars, so `undo` is trivial. Lens gate: pass after a one-time default | Turn on *Enable Profile Corrections* in Raw Defaults and confirm `rawmakase-cli render` applies it; test on one frame whether `exposure` is absolute or additive; pin the RAWmakase version per sequence (renders change between versions) |
| 3 | **ART** (RawTherapee as the alternative) | Per-frame `.arp` (ART) or `.pp3` with `[Exposure] Compensation` (RawTherapee), rendered by the CLI | Plain-text keys, deterministic; tlramp and Purelapse already write `.pp3`. ART is now preferred because its default profile already uses Sony's lens tables (pass out of the box) | Verify ART's `.arp` exposure key early. If RawTherapee is used instead, the `.pp3` writer must set the lens correction to Sony "metadata" mode explicitly (its stock default uses Lensfun). Check linearity in E11 |
| 4 | **vkdt** (experimental, **previews only**) | One `.cfg` per sequence with keyframe lines on exposure, rendered by `vkdt-cli` | GPU-only, real-time sequence preview | **Fails the lens gate** (no profile-based correction), so it must not produce final renders. Keyframe serialisation unverified; the Windows build is new |

The order was recommended in the report's section "Timelapse Studio should implement four backends,
in this order" and adjusted for lens correction in its section "Lens correction is a hard gate, and
Sony's own tables pass it best": ART moved ahead of RawTherapee, and vkdt dropped to previews only.

### Lens correction gate

The requirement is the user's decision; how it is applied here is a recommendation, pending the user's
decision and experiments. A backend may produce final frames only if it applies distortion and
vignetting correction automatically (by default, or after a one-time default preset), in its headless
render as well as its GUI.

- **Use Sony's own tables.** Every ARW carries distortion, vignetting and lateral-CA tables (SubIFD tags
  0x7037, 0x7032 and 0x7035), even with in-camera correction off; ARW 6.0 files from the A7 V and A7R VI
  carry them too. Lensfun lags: its master branch has 216 E-mount lenses, but 7 of 10 Sony lenses
  released in 2023–2026 are missing.
- **Adapted and manual lenses** (the user has some) write no tables into the ARW. They depend on
  Lensfun or a self-made profile in whichever editor is used.
- **Pin one backend per sequence.** Editors that use Sony's tables match Lightroom's geometry but
  brighten corners more than Adobe's profiles (1.95× against 1.81× at the corner, FE 55 F1.8 ZA at
  f/1.8). Switching backend partway through a sequence would show as a step in vignetting.
- **Measurement.** Vignetting correction changes brightness near the corners. Within one sequence it is
  the same for every frame (same lens and aperture), so it should hardly affect the fitted offsets, but
  compare backends on the same corrected output or on a centre crop (see E11).

Not planned:

- **RapidRAW** `.rrdata`: only if RapidRAW becomes the user's editor. The schema changes often, and
  sidecars hold `adjustments: null` until a slider moves. Lens gate: conditional, likely fail (Lensfun
  only, and opt-in).
- **darktable** XMP: history is binary per-module parameters with version migrations. Its exposure
  module's "automatic" deflicker pushes every frame to the same histogram percentile, which flattens
  intended day-to-night ramps, so use it only for flat sequences. Lens gate: pass after an auto-apply
  "embedded metadata" preset, which `darktable-cli` also loads.
- **LightCraft** `lc:settings`: the cleanest format but the least mature engine; revisit when it leaves
  alpha. Lens gate: conditional (Sony distortion only, on listed bodies: A7R VI yes, A7 V no).
- **Capture One, DxO PhotoLab**: undocumented `.cos` / `.dop`. Lens gate: Capture One passes on
  Lossless Compressed files only; DxO passes lens by lens (only where a lab module exists). With these
  editors, grade one flat look across the sequence, export 16-bit TIFFs, and let Timelapse Studio
  deflicker and ramp in the pixel domain. Since **Timelapse Studio 0.2.0** 16-bit TIFF / PNG frames
  are decoded, measured and corrected at full precision (0.1 kept only the high byte), and their
  colour profile (e.g. ProPhoto RGB) is converted to sRGB in floating point.

## Lightroom Classic backend

### Preferred channel: a Lightroom plugin [C8]

- A Lua plugin binds two localhost `LrSocket` ports and exchanges line-delimited JSON with the app.
  **lightroom-mcp** (MIT) already does exactly this and is the code to start from; MIDI2LR has used the
  same dual-port pattern for years.
- **Read:** `photo:getDevelopSettings()` gives `Exposure2012` and the crop keys for each frame.
- **Write:** `photo:applyDevelopSettings({ Exposure2012 = v }, "Deflicker")` for every frame, inside
  `catalog:withWriteAccessDo`. The result is one history step per photo, no "metadata was changed
  externally" badge, no `.acr` handling and no manual *Read Metadata from Files* step.
- **Previews:** `photo:requestJpegThumbnail(width, height, callback)` renders with the user's edits. It
  drives the multi-pass visual loop (measurement (b)) without a full export.
- **SDK limits:**
  - `LrDevelopController` acts only on the active photo with the Develop module open, so batch work must
    use `applyDevelopSettings`;
  - the research found no SDK call that triggers *Read Metadata from Files*, so a plugin can't automate
    the XMP path's Read step.
- **Open:** throughput for thousands of photos in one write transaction (timeouts) is unmeasured. Write
  in chunks; lightroom-mcp caps a write at 100 photos.

### Fallback channel: XMP sidecars

Use this when the plugin isn't installed or Lightroom is closed.

1. **Save Metadata to Files (required) [C3].** In Lightroom Classic, select all frames and use
   *Metadata → Save Metadata to Files* (Ctrl/Cmd+S). This makes sure every sidecar holds a complete `crs`
   block. Each `DSC06844.ARW` then has a `DSC06844.xmp`.
2. The app runs `check()`, measures, fits and writes the sidecars.
3. **Verify before prompting [C6].** Re-read every sidecar and confirm the written values are still
   there. Only then ask the user to run *Metadata → Read Metadata from Files* on the sequence.

Rules for the writer:

- **Process version [C1].** Process 2012 is `crs:ProcessVersion="6.7"`; the current version is `"15.4"`.
  Write `crs:Exposure2012` when the process version is 6.7 or higher, comparing numerically. If it is
  missing or lower (PV2003 / PV2010 use `crs:Exposure`), refuse and ask the user to update the process
  version in Lightroom.
- **Sidecars without a `crs` block [C3].** If `crs:HasSettings` is absent or false and there is no
  `Exposure2012`, treat it as "Save Metadata was not done": stop and ask. Never write a lone
  `Exposure2012`, because the Read step could then reset the frame's other settings. Only for frames
  that really have no edits, write `crs:ProcessVersion` and `crs:HasSettings="True"` together with the
  exposure. Verify this behaviour on a test set before relying on it.
- **Serialisation [C4].** Lightroom usually writes the attribute form on `rdf:Description`
  (`crs:Exposure2012="+0.35"`); ExifTool and other writers use the element form
  (`<crs:Exposure2012>+0.35</crs:Exposure2012>`). Read both and write back in the form found. Format the
  value signed with 2 decimals (`+0.35`, `-1.20`, `+0.00`) and clamp it to ±5.00. Update
  `xmp:MetadataDate` to the write time.
- **`.acr` sidecars [C2].** Since Lightroom Classic 15.x (the release notes say 15.1), photos with masks
  or AI edits (Denoise, Super Resolution, Distraction Removal) get a `<basename>.acr` next to the `.xmp`,
  and AI pixel data lives in the catalog's `.lrcat-data`. Back up, move and restore the `.xmp` and the
  `.acr` together, as one unit. Never edit the `.acr`.
- **Pick flags [C5].** Since Lightroom Classic 13.2, *Save* and *Read Metadata* also carry pick flags
  (`xmp:Pick`). They are not written retroactively, and there is a known bug where a flag is not saved
  when `xmp:Pick` is missing from the file. The Read step re-applies whatever flags the sidecars hold.
  Preserve `xmp:Pick` exactly as found (never add or remove it), and warn the user that flags changed
  after the Save step, or missing because of that bug, can be reset by the Read.
- **Overwrite race [C6].** With *Catalog Settings → Metadata → Automatically write changes into XMP*
  on, any Lightroom edit to these frames before the Read step makes Lightroom rewrite the sidecar and
  overwrite the new values. `verify()` right before the prompt catches this; report the affected
  frames and offer to rewrite them. Tell the user not to touch the frames until the Read is done.
- **File naming.** Raw files (ARW, CR3, NEF, ...) use `<basename>.xmp` in the same folder. DNG, JPEG and
  TIFF embed their XMP, so they need `exiftool` (or Adobe's XMP Toolkit) to rewrite; support raw
  sidecars first. `DSC01234.ARW` and `DSC01234.JPG` in one folder both map to `DSC01234.xmp`: detect such
  RAW+JPEG basename collisions and write sidecars only on behalf of the raw file.
- **Editing.** Use a namespace-aware parser (namespace
  `xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"`). Touch only `Exposure2012` and
  `MetadataDate` (plus `ProcessVersion` / `HasSettings` in the case above), and keep unknown attributes and
  child elements byte-for-byte where possible. Write to a temp file and rename it.
- **Backup and undo.** Back up every sidecar set (`.xmp` + `.acr`) before the first write (`.bak` files,
  or one zip per sequence), and offer an "undo deflicker" that restores them.

## ARW 6.0 fallback for the rawpy measurement

**Recommended, pending the user's decision and experiments** (PhotoHub report *Lightroom replacement
raw editors*, section "The rawpy path needs an ARW 6.0 fallback").

`rawpy` wraps LibRaw 0.22.x, which has no ARW 6.0 decoder. So `rawpy` will fail on Compressed and
Compressed HQ (lossy) files from an A7 V or A7R VI. ARW 4/5 files (A7 IV, A7R V, A1, A9 III, A6700 and
others, including the current test footage) are unaffected. The fallback is a chain, tried in order:

1. Detect compression type 32766 before decoding, and send those files down this chain.
2. Rebuild `rawpy` against LibRaw snapshot 202611, or the first LibRaw release that includes it.
3. Run rawler/dnglab from its main branch (ARW6 decoder merged 2026-10-26, after v0.8.0) as a
   subprocess that writes a DNG for `rawpy` to read.
4. Measure a neutral linear render from the active backend (RAWmakase decodes ARW 6.0); this is
   measurement (b).
5. Last resort: the embedded JPEG, measurement (c), flagged as camera-rendered and approximate.

Adobe DNG Converter also works, but its terms for automated use were not verified. A half-hour probe on
one ARW 6.0 sample settles whether any of this is needed. It only matters if such a body is on the
user's roadmap.

**DNG intermediates lose lens correction.** Adobe DNG Converter keeps only Sony's lateral CA for E-mount
bodies and drops distortion and vignetting. So a DNG from step 3 (or from Adobe DNG Converter) is fine
for a brightness measurement but must not feed a **final render**, unless the correction is written into
the DNG (ART-cli `--dng-lens-opcodes` and LightCraft can do this) or applied downstream from the
original ARW.

## AI denoise and timelapse

**Recommended, pending the user's decision and experiments** (same report).

- Default to classical noise reduction for sequences. The LRTimelapse author calls per-frame AI Denoise
  "not predictable": it is a non-linear process and can differ from frame to frame.
- Allow AI denoise on a sequence only after a flicker test passes (set T1 in E11).
- If it is used, pin the execution provider and precision, and fail loudly instead of falling back.
  darktable silently retries failed GPU inference on the CPU, and FP16 paths change pixel values.

## Later: holy-grail keyframing

LRTimelapse also interpolates other develop settings between keyframes (white balance `Temperature` /
`Tint`, `Shadows2012`, `Highlights2012`, crops, graduated filters) for day-to-night transitions. The same
writer interface carries those ramps: keyframes are frames the user edited, and every setting is
interpolated (linear or smooth) across the frames in between. In Lightroom the plugin's
`applyDevelopSettings` is the channel, with XMP as the fallback. RAWmakase reads the same crs numbers;
other engines need each setting remapped (see [Backends](#backends)).

## Reference projects

To study, not to depend on (too young or too copyleft to build on):

- **tlramp** (MIT): writes RawTherapee `.pp3` files; rejected darktable because its history is "an
  opaque binary blob per module".
- **Purelapse** (GPL, created 2026-11-18): writes exposure for ART, RawTherapee, darktable, RapidRAW or
  Lightroom Classic, then re-renders and corrects up to 3 times until residual flicker is below
  0.008 EV.
- **RapidTimelapse** (AGPL): interpolates RapidRAW settings into `.rrdata`.
- **LRTimelapse** 7.5.5: still requires Lightroom Classic or Camera Raw; its stand-alone mode makes
  8-bit sRGB JPEG intermediaries.

## Risks and open questions

- Lightroom's Exposure response is non-linear near the highlights, so convergence needs the
  measure-iterate loop (or a calibrated response curve per camera / process version).
- Speed on external drives: a raw decode of 379 × 61 MP ARW files at half size is slower than the JPEG
  1/8 draft. Cache the measurements the same way as now.
- XMP path, not verified yet:
  - whether Lightroom detects changed sidecars by file mtime or by `xmp:MetadataDate`, and whether
    `xmp:ModifyDate` also needs updating;
  - whether *Read Metadata from Files* keeps AI masks stored in `.acr` / `.lrcat-data` without forcing
    "Update AI settings".
- The editor decision may replace or add backends; the interface above is meant to absorb that.

## Test plan

Use the 2025-08-26 Copper Building sequence (379 ARW + the LR JPEG exports; see
`docs/deflicker-algorithm.md` for the JPEG-based baseline: flicker 1.18 → 0.054 predicted, 0.158
measured). Steps:

1. Write exposure values for a 50-frame subset, once through the plugin and once through XMP.
2. Re-export from Lightroom and measure the flicker.
3. Compare with the JPEG-based correction on the same frames, including the highlight behaviour on the
   copper facade.
4. XMP path edge cases:
   - a frame with a mask or AI Denoise (`.acr` backup and restore);
   - picked and rejected frames (flags survive the Read);
   - a Lightroom edit made between the write and the Read, with auto-write on (`verify()` catches it);
   - a sidecar without a `crs` block (refused);
   - a cropped sequence (measurement follows the crop).
5. **E11, deflicker backends** (proposed by the PhotoHub report *Lightroom replacement raw editors*;
   about 1–2 days):
   - the same 50-frame subset through the Lightroom plugin (baseline), a RAWmakase job, ART `.arp`
     (or RawTherapee `.pp3`) and vkdt `.cfg` (vkdt for previews only);
   - render every backend **with lens correction on**. Vignetting correction changes the measured
     brightness near the corners, so compare residual flicker on the same corrected output, or on a
     centre crop;
   - measure residual flicker and the copper-facade highlights for each, and how many passes each
     needs to converge;
   - set T1: 300 static frames, for denoise flicker and determinism (max-abs pixel difference between
     repeated renders);
   - an ARW 6.0 decode probe, if a new body is planned.

   E11 decides the default timelapse engine without Lightroom, whether LRTimelapse can be dropped, and
   whether `rawpy` needs the ARW 6.0 fallback now.

## Sources

Gathered by the photo studio research on 2026-12-11 (reports *AI photo video platform survey* and
*Lightroom replacement raw editors*, decision record *2026-12-11-raw-editor-lens-correction-requirement*,
notes *Raw editor lens correction*, decision record *2026-12-11-leave-lightroom-for-open-source*); not
re-checked here, except the 16-bit TIFF behaviour.

- Process versions: [RAWmakase `xmp/mod.rs`](https://github.com/pch/rawmakase/blob/HEAD/crates/rawmakase-interop/src/xmp/mod.rs)
- `.acr` sidecars: [Adobe: Save metadata to external sidecar files](https://helpx.adobe.com/lightroom-classic/desktop/organize-photos-in-lightroom-classic/create-xmp-acr-files.html)
- Auto-write and metadata basics: [Adobe: metadata basics](https://helpx.adobe.com/lightroom-classic/desktop/organize-photos-in-lightroom-classic/metadata-basics-actions.html)
- Pick-flag bug: [Adobe Community bug report](https://community.adobe.com/bug-reports-674/p-flag-not-saved-to-xmp-if-xmp-pick-missing-from-file-metadata-664216)
- `crs` tags (`HasSettings`, `HasCrop`, `Crop*`, `Exposure2012`): [ExifTool XMP tags](https://exiftool.org/TagNames/XMP.html)
- Lightroom SDK: [LrPhoto](https://lrc.mcor.dev/modules/LrPhoto.html), [LrCatalog](https://lrc.mcor.dev/modules/LrCatalog.html), [LrDevelopController](https://lrc.mcor.dev/modules/LrDevelopController.html) (reference mirror)
- Plugin bridge: [lightroom-mcp](https://github.com/Automaat/lightroom-mcp), [MIDI2LR](https://github.com/rsjaffe/MIDI2LR)
- The Read Metadata workflow: [LRTimelapse visual workflow](https://lrtimelapse.com/?p=23611)
- Backends: [RAWmakase headless](https://github.com/pch/rawmakase/blob/HEAD/docs/headless.md), [RAWmakase rendering quality](https://github.com/pch/rawmakase/blob/HEAD/docs/rendering-quality.md), [RawTherapee `procparams.cc`](https://github.com/RawTherapee/RawTherapee/blob/HEAD/rtengine/procparams.cc), [vkdt timelapse how-to](https://github.com/hanatos/vkdt/blob/master/doc/howto/timelapse/readme.md), [vkdt `graph-io.c`](https://github.com/hanatos/vkdt/blob/master/src/pipe/graph-io.c), [darktable exposure module](https://docs.darktable.org/usermanual/development/en/module-reference/processing-modules/exposure/)
- Reference projects: [tlramp](https://github.com/watak/tlramp), [Purelapse](https://github.com/Purelapse/purelapse), [RapidTimelapse](https://github.com/crispin81/RapidTimelapse), [LRTimelapse stand-alone mode](https://lrtimelapse.com/?p=53032)
- ARW 6.0: [LibRaw releases](https://github.com/LibRaw/LibRaw/releases), [LibRaw #776](https://github.com/LibRaw/LibRaw/issues/776), [dnglab #825](https://github.com/dnglab/dnglab/pull/825)
- AI denoise: [LRTimelapse forum](https://forum.lrtimelapse.com/printthread.php?tid=14479), [Lai et al., arXiv 1808.00449](https://arxiv.org/abs/1808.00449), [darktable neural restore](https://docs.darktable.org/usermanual/5.6/en/module-reference/utility-modules/shared/neural-restore/)
