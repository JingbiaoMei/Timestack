# Third-party software

Timelapse Studio's own code is released under the MIT licence (see `LICENSE`).

The **pip package** contains only that code; pip installs the libraries below separately.

The **standalone downloads** (Windows `.zip`, macOS `.app`, Linux `.tar.gz`) also bundle the
components below. Each stays under its own licence. All of them are separate files inside the
app folder (`_internal/` on Windows and Linux, `Contents/Frameworks` on macOS), so you can
inspect or replace any of them.

| Component | Licence | Source |
|---|---|---|
| Python runtime | PSF License 2.0 | https://www.python.org/downloads/source/ |
| Qt 6 (QtCore, QtGui, QtWidgets, QtSvg, QtOpenGL, plugins) | LGPL-3.0 | https://download.qt.io/official_releases/qt/ |
| PySide6, Shiboken6 (Qt for Python) | LGPL-3.0 | https://code.qt.io/cgit/pyside/pyside-setup.git |
| FFmpeg executable (via imageio-ffmpeg) | **GPL-3.0-or-later** (build includes x264, x265 and other GPL libraries) | see below |
| imageio-ffmpeg | BSD-2-Clause | https://github.com/imageio/imageio-ffmpeg |
| NumPy | BSD-3-Clause; bundled OpenBLAS (BSD-3-Clause) and GCC runtime libraries (GPL-3.0 with the GCC Runtime Library Exception) | https://github.com/numpy/numpy |
| SciPy | BSD-3-Clause; bundled libraries as for NumPy | https://github.com/scipy/scipy |
| Pillow | MIT-CMU; bundled libjpeg-turbo (IJG / BSD-3-Clause / zlib), libpng, zlib, libtiff, Little CMS (MIT), FreeType (FTL), libwebp (BSD-3-Clause), OpenJPEG (BSD-2-Clause) | https://github.com/python-pillow/Pillow |
| pyqtgraph | MIT | https://github.com/pyqtgraph/pyqtgraph |
| The stacking engine's libraries (zune-jpeg, jpeg-encoder, rayon and others) | MIT, and the IJG licence for jpeg-encoder; this software is based in part on the work of the Independent JPEG Group | every library with its licence: [ENGINE_LICENSES.txt](ENGINE_LICENSES.txt) |
| rawler (raw decoding, in the stacking engine) | LGPL-2.1 | <https://github.com/dnglab/dnglab>. The complete source of the engine is in this repository, so it can be rebuilt with a changed rawler: `python scripts/build_engine.py` |

## Qt / PySide6 (LGPL-3.0)

Qt and PySide6 are dynamically linked shared libraries, shipped unmodified as separate files. You
may replace them with compatible versions you built yourself. The LGPL-3.0 text is at
https://www.gnu.org/licenses/lgpl-3.0.html, and the GPL-3.0 that it extends is at
https://www.gnu.org/licenses/gpl-3.0.html.

## FFmpeg (GPL-3.0-or-later)

Timelapse Studio runs the FFmpeg program as a **separate process**: it writes video frames to its
standard input. It does not link to FFmpeg. The bundled executable comes unmodified from the
`imageio-ffmpeg` wheel for each platform. Run `tlstudio --self-test` to see its exact version, and
`ffmpeg -version` (the binary is in `imageio_ffmpeg/binaries/`) to see its build configuration.

Corresponding source code:

- FFmpeg: https://ffmpeg.org/download.html and https://git.ffmpeg.org/ffmpeg.git (the version string,
  e.g. `n9.0.2-17-g2a571b6068`, names the exact git commit)
- Build scripts and the source of every library in the Windows and Linux builds:
  https://github.com/BtbN/FFmpeg-Builds
- imageio-ffmpeg packaging: https://github.com/imageio/imageio-ffmpeg

If you can't get the complete corresponding source for the FFmpeg build in a particular
Timelapse Studio release from these links, open an issue on the project page. A copy will be
provided for at least three years after that release.

GPL-3.0 text: https://www.gnu.org/licenses/gpl-3.0.html
