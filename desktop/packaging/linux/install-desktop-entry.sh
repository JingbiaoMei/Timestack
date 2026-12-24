#!/usr/bin/env bash
# Add Timelapse Studio to your application menu (current user only). Run it from the extracted
# TimelapseStudio folder; run it again after moving the folder. Remove with --uninstall.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps"
desktop="$apps/io.github.jingbiaomei.TimelapseStudio.desktop"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$desktop" "$icons/timelapse-studio.png"
  echo "Removed the menu entry."
  exit 0
fi
mkdir -p "$apps" "$icons"
cp "$here/timelapse-studio.png" "$icons/timelapse-studio.png"
cat > "$desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Timelapse Studio
Comment=Deflicker timelapse sequences and export video
Exec="$here/TimelapseStudio" %f
Icon=timelapse-studio
Terminal=false
Categories=Graphics;Photography;AudioVideo;Video;
DESKTOP
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" >/dev/null 2>&1 || true
echo "Added Timelapse Studio to the application menu ($desktop)."
echo "Command-line tool: $here/tlstudio --help"
