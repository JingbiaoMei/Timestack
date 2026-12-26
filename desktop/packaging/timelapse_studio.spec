# PyInstaller spec for Windows, macOS and Linux. Build from the project root with
#     python scripts/build_app.py          (builds, self-tests and archives)
# or  pyinstaller --noconfirm --clean packaging/timelapse_studio.spec
#
# Produces dist/TimelapseStudio/ with two executables sharing one runtime:
#   TimelapseStudio(.exe)  GUI, no console window
#   tlstudio(.exe)         console: --batch, --self-test, --help
# On macOS additionally dist/TimelapseStudio.app (tlstudio is inside Contents/MacOS).
import sys
from pathlib import Path

from PyInstaller.utils.hooks import collect_data_files

ROOT = Path(SPECPATH).resolve().parent
sys.path.insert(0, str(ROOT))
from timelapse_studio._version import __version__ as VERSION  # noqa: E402

import imageio_ffmpeg  # noqa: E402

ffmpeg = Path(imageio_ffmpeg.get_ffmpeg_exe())
engine = ROOT / "timelapse_studio" / "bin" / ("timestack-engine.exe" if sys.platform == "win32" else "timestack-engine")
if not engine.is_file():
    raise SystemExit("Build the stacking engine first: python scripts/build_engine.py")
binaries = [(str(ffmpeg), "imageio_ffmpeg/binaries"),          # collected as binaries: signed on macOS
            (str(engine), "timelapse_studio/bin")]
datas = collect_data_files("pyqtgraph", excludes=["**/examples/**"])
datas += [(str(ROOT / "timelapse_studio" / "resources"), "timelapse_studio/resources"),
          (str(ROOT / "LICENSE"), "."), (str(ROOT / "THIRD_PARTY_NOTICES.md"), "."),
          (str(ROOT / "ENGINE_LICENSES.txt"), ".")]

excludes = [
    "tkinter", "pydoc_data", "pkg_resources", "setuptools", "pytest", "IPython", "matplotlib",
    "pyqtgraph.examples", "pyqtgraph.opengl", "pyqtgraph.jupyter",
    # Qt modules the app never uses (pyqtgraph needs Core, Gui, Widgets, Svg, OpenGL(Widgets), Test)
    "PySide6.QtNetwork", "PySide6.QtQml", "PySide6.QtQuick", "PySide6.QtQuickWidgets", "PySide6.QtPdf",
    "PySide6.QtPdfWidgets", "PySide6.QtWebEngineCore", "PySide6.QtWebEngineWidgets", "PySide6.QtMultimedia",
    "PySide6.QtSql", "PySide6.QtXml", "PySide6.QtDBus", "PySide6.QtConcurrent", "PySide6.QtDesigner",
    "PySide6.QtHelp", "PySide6.QtUiTools", "PySide6.Qt3DCore", "PySide6.QtCharts", "PySide6.QtDataVisualization",
    "PySide6.QtBluetooth", "PySide6.QtPositioning", "PySide6.QtSerialPort", "PySide6.QtSensors",
]

a = Analysis(
    [str(ROOT / "launch.py")],
    pathex=[str(ROOT)],
    binaries=binaries,
    datas=datas,
    hiddenimports=["timelapse_studio.gui", "timelapse_studio.stacking", "timelapse_studio.stack_window", "timelapse_studio.selftest", "pyqtgraph.exporters"],
    excludes=excludes,
    noarchive=False,
    optimize=0,
)

# Drop large Qt pieces a widgets app does not load (software OpenGL fallback, QML/Quick, PDF, network).
DROP = ("opengl32sw", "Qt6Quick", "Qt6Qml", "Qt6Pdf", "Qt6Network", "Qt6VirtualKeyboard",
        "libQt6Quick", "libQt6Qml", "libQt6Pdf", "libQt6Network", "libQt6VirtualKeyboard")
a.binaries = [b for b in a.binaries if not Path(b[0]).name.startswith(DROP)]
a.datas = [d for d in a.datas if "/translations/qtwebengine" not in d[0].replace("\\", "/")]

pyz = PYZ(a.pure)
icon = str(ROOT / "packaging" / ("icon.icns" if sys.platform == "darwin" else "icon.ico"))

version_file = None
if sys.platform == "win32":
    from PyInstaller.utils.win32 import versioninfo as vi
    nums = tuple(int(x) for x in (VERSION.split(".") + ["0", "0", "0"])[:4] if x.isdigit())
    nums = (nums + (0, 0, 0, 0))[:4]
    version_file = vi.VSVersionInfo(
        ffi=vi.FixedFileInfo(filevers=nums, prodvers=nums),
        kids=[vi.StringFileInfo([vi.StringTable("040904B0", [
            vi.StringStruct("ProductName", "Timelapse Studio"),
            vi.StringStruct("FileDescription", "Timelapse Studio - timelapse deflicker and video export"),
            vi.StringStruct("FileVersion", VERSION), vi.StringStruct("ProductVersion", VERSION),
            vi.StringStruct("LegalCopyright", "MIT licence"),
            vi.StringStruct("OriginalFilename", "TimelapseStudio.exe")])]),
            vi.VarFileInfo([vi.VarStruct("Translation", [0x0409, 1200])])])


def make_exe(name, console):
    return EXE(pyz, a.scripts, [], exclude_binaries=True, name=name, debug=False,
               bootloader_ignore_signals=False, strip=False, upx=False, console=console,
               disable_windowed_traceback=False, argv_emulation=False, target_arch=None,
               codesign_identity=None, entitlements_file=None, icon=icon, version=version_file)


gui_exe = make_exe("TimelapseStudio", console=False)
cli_exe = make_exe("tlstudio", console=True)
coll = COLLECT(gui_exe, cli_exe, a.binaries, a.datas, strip=False, upx=False, name="TimelapseStudio")

if sys.platform == "darwin":
    app = BUNDLE(
        coll,
        name="TimelapseStudio.app",
        icon=icon,
        bundle_identifier="io.github.jingbiaomei.timelapsestudio",
        version=VERSION,
        info_plist={
            "CFBundleDisplayName": "Timelapse Studio",
            "CFBundleName": "Timelapse Studio",
            "CFBundleShortVersionString": VERSION,
            "CFBundleVersion": VERSION,
            "NSHighResolutionCapable": True,
            "NSRequiresAquaSystemAppearance": False,
            "LSMinimumSystemVersion": "12.0",
        },
    )
