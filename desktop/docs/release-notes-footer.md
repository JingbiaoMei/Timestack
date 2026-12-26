
---

### Downloads

| System | File | First start |
|---|---|---|
| Windows 10/11 (x64) | `TimelapseStudio-*-windows-x64.zip` | Unzip, run `TimelapseStudio.exe`. If SmartScreen says "Windows protected your PC", choose **More info → Run anyway** (the app is not code-signed yet). |
| macOS 14+ Apple Silicon | `TimelapseStudio-*-macos-arm64.zip` | Unzip, move to Applications, open it. If macOS says it can't check the app, open **System Settings → Privacy & Security** and choose **Open Anyway** (the app is not notarized). |
| macOS 14+ Intel | `TimelapseStudio-*-macos-x64.zip` | As above. |
| Linux x64 (glibc 2.35+, e.g. Ubuntu 22.04+) | `TimelapseStudio-*-linux-x64.tar.gz` | Extract, run `./TimelapseStudio`. Optional: `./install-desktop-entry.sh` adds a menu entry. Needs `libxcb-cursor0` on X11. |
| Any (Python 3.10+) | The `.whl` below: `pipx install <its download link>` (not on PyPI yet) | Commands: `timelapse-studio` (app), `tlstudio` (console). |

Every download includes `tlstudio` for batch rendering (`tlstudio --batch FOLDER ...`), stacking (`tlstudio --stack hdr
FOLDER ...`) and `tlstudio --self-test`. The `.whl` has no stacking engine: use one of the apps for stacking.
