#!/usr/bin/env bash
# Build the installation packages on this machine (ROADMAP E1–E3): Linux .deb, .rpm and AppImage, and the Windows
# installer (NSIS, cross-built with cargo-xwin – no Windows machine needed), plus the German guide (PDF, from
# docs/anleitung/ – also inside every package). Each package is checked, then all land with their checksums in
# target/packages/<version>/.
#   scripts/package.sh            all packages
#   scripts/package.sh linux      only the Linux ones
#   scripts/package.sh windows    only the Windows installer
# Needs (once): rustup target add x86_64-pc-windows-msvc; cargo install --locked cargo-xwin cargo-about;
# NSIS (makensis), clang/lld (Fedora: dnf install mingw32-nsis clang lld); for AppImage: an internet connection
# the first time (Tauri fetches linuxdeploy). The diocese's forms are never part of a package (they aren't in git
# and aren't compiled in) – the checks below make sure of it.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
what="${1:-all}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="target/packages/$version"
step() { printf '\n== %s\n' "$*"; }
fail() { echo "FEHLER: $*" >&2; exit 1; }

step "licence texts of the bundled libraries"
mkdir -p target/licenses
cargo about generate --workspace --fail about.hbs -o target/licenses/THIRD-PARTY-RUST.txt 2>/dev/null
(cd app && node scripts/web-licenses.mjs) > target/licenses/THIRD-PARTY-WEB.txt
cat target/licenses/THIRD-PARTY-RUST.txt target/licenses/THIRD-PARTY-WEB.txt > target/licenses/THIRD-PARTY-LICENSES.txt
echo "$(grep -c ' – used by:' target/licenses/THIRD-PARTY-RUST.txt) Rust licences, \
$(grep -c '^-\{80\}$' target/licenses/THIRD-PARTY-WEB.txt) web libraries"

step "guide (PDF)"
mkdir -p target/guide
uv run --quiet --no-project --with markdown --with weasyprint python scripts/guide.py target/guide/Dienstwerk-Anleitung.pdf "$version"
echo "target/guide/Dienstwerk-Anleitung.pdf"

tauri_build() { (cd app && npx tauri build --config src-tauri/tauri.bundle.json "$@"); }
mkdir -p "$out"

# contents of a package (one path per line), to check what went in
must_have() { # list name pattern…
  local list=$1 name=$2; shift 2
  for p in "$@"; do grep -qE "$p" "$list" || fail "$name: $p fehlt"; done
  ! grep -qiE '\.xlsx?$' "$list" || fail "$name enthält eine Excel-Datei (Formulare dürfen nicht mitgeliefert werden)"
}

if [[ $what == all || $what == linux ]]; then
  step "Linux: command line and app (release)"
  cargo build --quiet --release -p dienstwerk-cli
  tauri_build --bundles deb,rpm,appimage
  bundle=target/release/bundle
  # (exactly this version's files – the bundle folders keep those of earlier builds)
  deb="$bundle/deb/Dienstwerk_${version}_amd64.deb" rpm="$bundle/rpm/Dienstwerk-${version/-/\~}-1.x86_64.rpm"
  appimage="$bundle/appimage/Dienstwerk_${version}_amd64.AppImage"
  for f in "$deb" "$rpm" "$appimage"; do [[ -f $f ]] || fail "$f fehlt"; done
  tmp=$(mktemp -d)
  dpkg-deb -c "$deb" | awk '{print $6}' > "$tmp/deb"
  must_have "$tmp/deb" .deb 'usr/bin/dienstwerk$' 'usr/bin/dienstwerk-app$' 'licenses/THIRD-PARTY-LICENSES.txt$' \
    'licenses/LICENSE$' 'licenses/LICENSE-Liberation-OFL.txt$' 'applications/Dienstwerk.desktop$' \
    'Dienstwerk-Anleitung.pdf$'
  rpm -qlp "$rpm" 2>/dev/null > "$tmp/rpm"
  must_have "$tmp/rpm" .rpm '/usr/bin/dienstwerk$' '/usr/bin/dienstwerk-app$' 'licenses/THIRD-PARTY-LICENSES.txt$' \
    'Dienstwerk-Anleitung.pdf$'
  (cd "$tmp" && "$OLDPWD/$appimage" --appimage-extract >/dev/null && find squashfs-root > appimage)
  must_have "$tmp/appimage" AppImage 'usr/bin/dienstwerk-app$' 'licenses/THIRD-PARTY-LICENSES.txt$'
  rm -rf "$tmp"
  rm -f "$out"/*.deb "$out"/*.rpm "$out"/*.AppImage
  cp "$deb" "$rpm" "$appimage" "$out/"
fi

if [[ $what == all || $what == windows ]]; then
  step "Windows: installer (cross-built)"
  tauri_build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis
  exe="target/x86_64-pc-windows-msvc/release/bundle/nsis/Dienstwerk_${version}_x64-setup.exe"
  [[ -f $exe ]] || fail "$exe fehlt"
  if command -v 7z >/dev/null; then
    tmp=$(mktemp -d)
    7z l -slt "$exe" | sed -n 's/^Path = //p' > "$tmp/exe"
    must_have "$tmp/exe" Windows-Installer 'dienstwerk-app.exe$' 'THIRD-PARTY-LICENSES.txt$' 'Dienstwerk-Anleitung.pdf$'
    rm -rf "$tmp"
  else
    echo "(7z missing: contents of the Windows installer not checked)"
  fi
  rm -f "$out"/*.exe
  cp "$exe" "$out/"
fi

step "packages"
cp target/guide/Dienstwerk-Anleitung.pdf "$out/"
(cd "$out" && rm -f SHA256SUMS && sha256sum -- * > SHA256SUMS && ls -lh -- * | awk '{print $5, $9}')
echo "→ $out"
