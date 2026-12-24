# Docs

| Document | What it is |
|---|---|
| [deflicker-algorithm.md](deflicker-algorithm.md) | How brightness is measured, fitted and corrected: formulas, defaults, robustness rules, accuracy on real footage. Reusable reference. |
| [RELEASING.md](RELEASING.md) | How to cut a release, PyPI setup, code-signing options, licence obligations of the downloads. |
| [sidecar-format.md](sidecar-format.md) | The `<video>.tls.json` file written next to every render: fields, stability rules, example. For tools that link clips back to their frames. |
| [release-notes-footer.md](release-notes-footer.md) | Download / first-start table appended to every GitHub release. |
| [analysis/2026-12-10-release-readiness-review.md](analysis/2026-12-10-release-readiness-review.md) | Review before the first public release: every finding and how it was resolved. |
| [analysis/2026-12-10-stacking-strategy.md](analysis/2026-12-10-stacking-strategy.md) | Whether and where to build stacking / alignment (landscape, nightscape, deep sky). Decision recorded. |
| [analysis/2026-12-11-android-stacking-feasibility.md](analysis/2026-12-11-android-stacking-feasibility.md) | Whether a phone can run stacking: yes for star trails and nightscapes, not worth it for deep sky. Constraints, architecture (shared native core), suggested app scope. Decided 2026-12-12: OnePlus 15, Sony files and phone photos. Now being built as [Timestack](https://github.com/JingbiaoMei/Timestack) (called NightStack until 2026-12-22). |
| [ideas/raw-xmp-deflicker-workflow.md](ideas/raw-xmp-deflicker-workflow.md) | **Planned for the all-in-one photo studio:** deflicker raw files with per-frame exposure offsets written into the raw editor (Lightroom plugin first, XMP sidecars as fallback). Revised 2026-12-11 with the photo studio's research: recommended backend order (Lightroom, RAWmakase, ART, vkdt for previews), lens-correction gate, ARW 6.0 fallback, experiment E11. The user is leaving Lightroom (RAWmakase trial); Lightroom stays the reference baseline. |

The `analysis/` and `ideas/` notes are also meant as references for the planned all-in-one photo studio.
