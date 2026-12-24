# Release-readiness review (before v0.1.0)

*2026-12-10. Starting point: the code from the earlier session (`TimelapseStudio.zip`, self-described
version 1.0.0). Goal: publish on GitHub as a released package for Windows, macOS and Linux.*

## Verdict

The engine was sound and well separated from the GUI. The gaps were in packaging, release engineering,
failure visibility and a few correctness edges. All findings below are resolved or documented for
v0.1.0, except code signing, which needs an external account (see RELEASING.md).

## Findings and resolutions

| # | Finding | Severity | Resolution |
|---|---|---|---|
| 1 | No licence; the downloads bundle GPL FFmpeg and LGPL Qt without notices | Blocker | `LICENSE` (MIT) and `THIRD_PARTY_NOTICES.md` (components, licences, sources, written offer for the FFmpeg source), copied into every download and the wheel |
| 2 | Not installable with pip: no `pyproject.toml`, no commands, version hard-coded as "1.0.0" | Blocker | `pyproject.toml` (hatchling), commands `timelapse-studio` (GUI) and `tlstudio` (console), version in `timelapse_studio/_version.py`, reset to **0.1.0** |
| 3 | No tests; CI built the Windows exe but did not release anything | Blocker | 45 pytest tests (engine, render, CLI, GUI offscreen, packaging); `ci.yml` (lint + tests on Linux py3.10/3.14, Windows, macOS arm64 + Intel); `release.yml` (4 app builds, each self-tested, plus wheel and sdist → draft GitHub Release; optional PyPI) |
| 4 | Windowed exe has no console, so `TimelapseStudio.exe --batch` printed nothing | Blocker | Second executable `tlstudio(.exe)` (console) in the same folder / .app, sharing one runtime |
| 5 | Startup failures were silent under `pythonw` / windowed builds | Blocker | Fatal-error handler (Qt dialog, Win32 MessageBox, or stderr), `faulthandler` → `crash.log`, rotating log in the platform log folder, stdout/stderr redirected when absent, **Help → Open log folder** |
| 6 | Embedded ICC profiles ignored, so Adobe RGB / P3 exports rendered with wrong colours | High | Non-sRGB RGB profiles converted to sRGB on decode (lcms, relative colorimetric + BPC, thread-safe cached transforms); new "Colour profile" check; cache version 2 re-measures only affected frames |
| 7 | Closing during a render killed the thread with no cleanup, so ffmpeg could finalise a truncated video under the real name. Possibly also the "exe does not exit" report | High | Renders go to `<name>.partial.<ext>` and are renamed on success (an existing video is never destroyed). `closeEvent` cancels and waits; `run_gui` force-exits if worker threads are stuck on a slow drive |
| 8 | Exe 339 MB; full `PySide6` pulled in WebEngine / QML / PDF | Medium | `PySide6-Essentials` dependency; spec excludes unused Qt modules and drops QML/Quick/PDF/Network/software-OpenGL binaries; UPX off (it breaks Qt DLLs and triggers antivirus) |
| 9 | Unsigned exe → SmartScreen / Gatekeeper warnings | Medium | Documented in the README and release notes (how to allow); signing options in RELEASING.md. **Open:** needs a SignPath / Apple Developer account |
| 10 | README screenshot showed a test path (`/home/claude/gui_test/...`) | Low | Retaken on the real sequence with `scripts/screenshot.py` |
| 11 | 8-bit correction applied after the resize leaves histogram gaps (banding risk) | Low | Correction now applied before the downscale (no extra cost); ProRes renders through a 16-bit float pipeline (within 0.09 levels of the prediction) |
| 12 | All preview thumbnails held in RAM (~600 MB for 10k frames), and the whole thumbnail file rewritten every 15 s during analysis | Low | Append-only `thumbs-N.bin` with on-disk random access; only the small index is saved periodically; compaction writes a new file (safe while a window still reads the old one) |
| 13 | `.write_test` probe file left in sequence folders | Low | Probe via `tempfile.TemporaryFile`; stale probe files are removed |
| 14 | `29.97` fps passed as a decimal | Low | NTSC rates passed as exact rationals (30000/1001 etc.) |
| 15 | `build\TimelapseStudio\TimelapseStudio.exe` (a non-working intermediate) left next to the real one | Low | `scripts/build_app.py` deletes `build/` after building; the README explains |
| 16 | `.bat` scripts always paused, and always reused an old `.venv` even after the requirements changed | Low | `TLS_NO_PAUSE=1` for unattended runs; requirements stamp triggers an update; prefers Python 3.13/3.12 with known-good wheels |
| 17 | `.gitignore` ignored `*.spec` (would have dropped the build spec) | Low | Fixed; `.gitattributes` keeps CRLF for `.bat` and LF for `.sh` |
| 18 | macOS / Linux support only via `run.sh` | Feature | macOS arm64 + Intel `.app` builds, Linux tarball with desktop-entry installer, per-OS venvs (`.venv-darwin`, `.venv-linux`) so a shared folder never clashes with Windows' `.venv` |
| 19 | Settings / log in `~/.timelapse_studio` on every OS | Low | Platform locations: `%LOCALAPPDATA%\TimelapseStudio`, `~/Library/Application Support` + `~/Library/Logs`, XDG on Linux |
| 20 | Exported chart PNG used the current (possibly zoomed) view | Low | Export always shows the whole sequence, then restores the zoom |
| 21 | Opening and closing a folder changed its saved settings (smoothness 120 → 119.7): sliders returned their rounded position instead of the value set | Low | Sliders keep the exact value until the user moves them; regression test |
| 22 | "0 MP" shown for small frames | Cosmetic | One decimal below 10 MP |

## The "exe does not exit" report

Reproduced on 2026-12-10 with the pre-release build (the original folder's `dist\`): the exe
started, showed its window, and exited cleanly on close, both with no folder and with the 379-frame
sequence open. There were no crash events in the Windows event log and no app log. The fixes that cover
the remaining likely causes are in rows 5, 7 and 15:

- the intermediate `build\` exe (doesn't start at all);
- a silent startup failure (now logged and shown);
- closing while background work was still running on the slow drive (now cancelled, waited for, and
  force-exited if stuck).

## Verification done

- **Source, WSL / Linux:** 46 tests pass; ruff clean; `run.sh` from a brand-new environment → self-test PASS.
- **pip package:** wheel built with hatchling, installed into a fresh venv; `tlstudio --self-test` PASS,
  `timelapse-studio --gui-smoke-test` PASS.
- **Frozen Linux build** (PyInstaller 6.22, Python 3.11): `tlstudio --self-test` 6/6 PASS, GUI executable
  smoke test PASS. 500 MB unpacked, 205 MB tar.gz.
- **Frozen Windows build:** see the section below.
- **Workflows:** validated with actionlint. They can only be fully exercised on GitHub (macOS builds
  in particular have not been run on real hardware).

## Windows verification (Windows 11, 24 threads, Python 3.13 via the py launcher)

Run from WSL through Windows interop, in a fresh copy of the source under `%TEMP%`, like a user who just
downloaded it:

| Step | Result |
|---|---|
| `run_windows.bat --setup-only`, first run | Picked `py -3.13`, created `.venv`, installed PySide6-Essentials 6.12.1, NumPy 2.5.5, SciPy 1.18.1, Pillow 13 |
| Second run (requirements unchanged) | 0.5 s, no reinstall |
| `batch_render.bat <synthetic folder> --size 640x360 --codec h265` | Checks pass, video written, exit 0 |
| `build_exe.bat` (PyInstaller 6.22.3) | Built in 163 s; `build\` removed; 322 MB folder, **133 MB zip** (was 339 MB unzipped) |
| Frozen `tlstudio.exe --self-test` | 6/6 PASS (H.264, H.265, ProRes) |
| Frozen `TimelapseStudio.exe --gui-smoke-test` (windowed exe, offscreen) | exit code 0 |
| README screenshot from the real sequence (`scripts/screenshot.py`, Windows Python) | Done; the sequence's saved settings were left untouched |

### Real-footage 4K benchmark (frozen `tlstudio.exe --batch`)

379 frames, 9504 × 5346 JPEG on drive E:, rendered to 3840 × 2160 H.264 CRF 16 (12.6 s of video, 202 MB):

| Run | Time | Throughput |
|---|---|---|
| 8 workers (default), files not yet in the OS cache | 53.0 s | 7.2 fps |
| 8 workers, cached | 38.9 s | 9.7 fps |
| 16 workers, cached | 38.2 s | 9.9 fps |
| 22 workers, cached | 32.3 s | 11.7 fps |
| 8 workers, preset ultrafast, cached | 35.3 s (378 MB file) | 10.7 fps |

Deflicker on this run: flicker 1.18 → 0.054, correction −0.22 … +0.40 EV, identical to the earlier
verification. **Follow-up (not a blocker):** throughput hardly depends on the worker count or the encoder
preset. The likely limit is the in-order frame pipeline into ffmpeg (or reading from E:), but it hasn't
been profiled. Profile before changing the defaults. At about 10 fps, a 720-frame sequence takes about
75 s at 4K.

## Not verified locally

- **macOS builds** (arm64 and Intel). They run only in GitHub Actions; the release workflow runs the same
  self-test and GUI smoke test on them, so a broken build fails the workflow instead of shipping.
- **Linux desktop session.** The frozen Linux build was tested offscreen in WSL, not on a desktop with
  X11 / Wayland.
- **Code signing.** It needs accounts (see RELEASING.md).
