#!/usr/bin/env bash
# Registers a desktop entry for the dev build so Linux desktops (and WSLg's Windows
# taskbar) show Lizard's icon instead of a generic one. User-level only; undo with:
#   rm ~/.local/share/applications/lizard-epub-reader.desktop ~/.local/share/icons/hicolor/*/apps/lizard-epub-reader.png
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
icons="$here/src-tauri/icons"
for size in 32 64 128; do
  dir="$HOME/.local/share/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$dir"
  cp "$icons/${size}x${size}.png" "$dir/lizard-epub-reader.png"
done
mkdir -p "$HOME/.local/share/icons/hicolor/256x256/apps"
cp "$icons/128x128@2x.png" "$HOME/.local/share/icons/hicolor/256x256/apps/lizard-epub-reader.png"
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/lizard-epub-reader.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Lizard
Comment=Offline EPUB reader
Exec=$here/src-tauri/target/debug/lizard-epub-reader
Icon=lizard-epub-reader
StartupWMClass=lizard-epub-reader
Categories=Office;Viewer;
Terminal=false
DESKTOP
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
echo "Installed desktop entry and icons for lizard-epub-reader"
