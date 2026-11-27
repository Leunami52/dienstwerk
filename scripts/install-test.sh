#!/usr/bin/env bash
# A test installation of Dienstwerk 2 next to the 1.x in daily use – everything in ~/Dienstwerk-Test:
#   Dienstwerk.AppImage   the newest AppImage from target/packages/ (scripts/package.sh linux)
#   dienstwerk-test       launcher: own settings and state (config/, state/) – never the real data set
#   Daten/                with --copy-data: a copy of the real data folder (taken once, never overwritten)
# plus the menu entry "Dienstwerk 2 (Test)". Run again after a new build: only the AppImage is replaced.
# The menu entry is named Dienstwerk.desktop – the name the window reports, so the desktop shows its icon.
# Remove everything: rm -r ~/Dienstwerk-Test ~/.local/share/applications/Dienstwerk.desktop
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
home="$HOME/Dienstwerk-Test"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
appimage=$(ls target/packages/"$version"/*.AppImage 2>/dev/null | head -1 || true)
[[ -n $appimage ]] || { echo "no AppImage in target/packages/$version – first: scripts/package.sh linux" >&2; exit 1; }

mkdir -p "$home/config" "$home/state"
cp "$appimage" "$home/Dienstwerk.AppImage.new" && chmod +x "$home/Dienstwerk.AppImage.new"
mv -f "$home/Dienstwerk.AppImage.new" "$home/Dienstwerk.AppImage"
cp app/src-tauri/icons/128x128.png "$home/icon.png"

cat > "$home/dienstwerk-test" <<LAUNCHER
#!/bin/sh
# Dienstwerk 2 (Test): own settings and state – the 1.x settings (~/.config/dienstwerk) stay untouched.
export DIENSTWERK_CONFIG_DIR="$home/config" DIENSTWERK_STATE_DIR="$home/state"
exec "$home/Dienstwerk.AppImage" "\$@"
LAUNCHER
chmod +x "$home/dienstwerk-test"

mkdir -p "$HOME/.local/share/applications"
rm -f "$HOME/.local/share/applications/dienstwerk-test.desktop"   # the earlier name
cat > "$HOME/.local/share/applications/Dienstwerk.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Dienstwerk 2 (Test)
Comment=Testversion – eigene Einstellungen, nicht der echte Datenbestand
Exec=$home/dienstwerk-test
Icon=$home/icon.png
Categories=Office;
Terminal=false
StartupWMClass=Dienstwerk
DESKTOP
command -v update-desktop-database >/dev/null && update-desktop-database -q "$HOME/.local/share/applications" || true

if [[ ${1:-} == --copy-data ]]; then
  real=$(sed -n 's/^data_dir = "\(.*\)"/\1/p' "$HOME/.config/dienstwerk/config.toml")
  if [[ -e $home/Daten ]]; then
    echo "Daten/ exists – left as it is (delete it for a fresh copy)"
  else
    cp -a "$real" "$home/Daten"
    rm -f "$home/Daten/.dienstwerk.sqlite.tmp"
    echo "copied the real data folder to $home/Daten"
  fi
  # personal data for the forms (only this machine; not if the test has its own already)
  [[ -e $home/config/profile.toml || ! -e $HOME/.config/dienstwerk/profile.toml ]] ||
    cp "$HOME/.config/dienstwerk/profile.toml" "$home/config/profile.toml"
fi
echo "Dienstwerk $version (Test) → $home  (menu: „Dienstwerk 2 (Test)“)"
