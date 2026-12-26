# Releasing Timelapse Studio

Run the commands from `desktop/`. The workflows are in `.github/workflows/` at the top of the repository.

## Every release

1. Update `timelapse_studio/_version.py` and add a `## [x.y.z] - YYYY-MM-DD` section to `CHANGELOG.md`
   (the tests check that both match).
2. Run the checks locally: `scripts/test.sh` (macOS / Linux) or `pip install -e ".[dev]" && pytest && ruff check .`.
3. Commit, then tag and push:

   ```
   git tag desktop-v0.3.0
   git push origin main desktop-v0.3.0
   ```

4. The **Timelapse Studio release** workflow (`.github/workflows/desktop-release.yml`) then:
   - builds the stacking engine (Rust, `desktop/engine/`) and the apps on `windows-latest`, `macos-15` (Apple Silicon), `macos-15-intel` and `ubuntu-22.04`,
   - runs `tlstudio --self-test` and the GUI smoke test **on each frozen app**,
   - builds the wheel and sdist,
   - creates a **draft** GitHub Release. The notes are the CHANGELOG section plus
     `docs/release-notes-footer.md`, and all downloads are attached.
5. Open the draft on the Releases page, download one build and try it, then click **Publish release** with
   **Set as the latest release** off: the README's Android download links to the latest release.

To build all apps without releasing (e.g. to test a change to the spec), run that workflow manually
(**Actions → Timelapse Studio release → Run workflow**). The builds appear as workflow artifacts.

The tag must equal `desktop-v` + the package version, otherwise the workflow stops before building.

## Publishing to PyPI (optional, one-time setup)

The `pypi` job uses PyPI *trusted publishing* (no API token stored in GitHub):

1. On https://pypi.org/manage/account/publishing/ add a pending publisher: project `timelapse-studio`,
   owner `JingbiaoMei`, repository `Timestack`, workflow `desktop-release.yml`, environment `pypi`.
2. In the GitHub repository: **Settings → Environments → New environment** `pypi` (optionally require
   approval), and **Settings → Variables → Actions → New repository variable** `PUBLISH_TO_PYPI` = `true`.

The next tag then also uploads to PyPI, after the GitHub release job. The name `timelapse-studio` was
free on PyPI on 2026-12-10. Once the package is on PyPI, change the install lines in `README.md` and
`docs/release-notes-footer.md` back to `pipx install timelapse-studio` (they point at the release wheel until then).

## Code signing (not set up yet)

Unsigned downloads work but show a warning on first start (documented in the README and release notes).

- **Windows:** [SignPath Foundation](https://signpath.org/) signs open-source projects for free (apply
  with the repository; signing then runs as a GitHub Action step). [Azure Trusted Signing](https://learn.microsoft.com/azure/trusted-signing/)
  is the paid alternative (about USD 10/month) with an `azure/trusted-signing-action` step. Sign
  `TimelapseStudio.exe` and `tlstudio.exe` before zipping (in `scripts/build_app.py`, after `build()`).
- **macOS:** needs an Apple Developer ID (USD 99/year). Sign with
  `codesign --deep --options runtime --sign "Developer ID Application: ..."`, then notarize with
  `xcrun notarytool submit --wait` and `xcrun stapler staple`. Until then PyInstaller's ad-hoc signature
  lets the app run once the user allows it in Privacy & Security.

## Licence obligations for the downloads

The app code is MIT. The standalone downloads bundle third-party components; `THIRD_PARTY_NOTICES.md` is
copied into every download and lists them. Three need attention:

- **Qt / PySide6 (LGPL-3.0):** satisfied by shipping the unmodified shared libraries as separate,
  replaceable files (PyInstaller's one-folder mode, which we use) and including the notice.
  Don't switch to PyInstaller `--onefile` without re-checking this.
- **The stacking engine's crates:** listed with their licences in `ENGINE_LICENSES.txt`, written by
  `../scripts/licenses.py` (CI checks that it is current).
- **FFmpeg (GPL-3.0):** we redistribute the unmodified executable from the `imageio-ffmpeg` wheels and
  run it as a separate process, so the GPL does not extend to our code. Redistributing the binary does
  oblige us to make its corresponding source available. `THIRD_PARTY_NOTICES.md` points to the upstream
  sources and contains a written offer to provide them on request for three years. For stricter
  compliance, the release workflow could also attach the FFmpeg source archive for the bundled commit
  (the version string, e.g. `n9.0.2-17-g2a571b6068`, names the commit).

## Platform notes

| Build | Runner | Notes |
|---|---|---|
| Windows x64 | `windows-latest` | One folder with `TimelapseStudio.exe` (windowed) and `tlstudio.exe` (console). |
| macOS arm64 | `macos-15` | `TimelapseStudio.app`, zipped with `ditto` (keeps signatures and symlinks). PySide6 wheels need macOS 14+. |
| macOS x64 | `macos-15-intel` | GitHub keeps Intel macOS runners until the macOS 15 image retires (2027). |
| Linux x64 | `ubuntu-22.04` | Built on the oldest supported glibc (2.35) so it runs on most current distributions. Qt's xcb plugin needs the system `libxcb-cursor0`. |

Sizes (0.1.0, unpacked): about 500 MB on Linux, of which the static FFmpeg build is 170 MB, Qt 105 MB,
and NumPy + SciPy 115 MB. The archive is about 200 MB.
