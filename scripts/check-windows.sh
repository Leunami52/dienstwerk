#!/usr/bin/env bash
# The Windows tests on this machine: core, PDF and command line built for Windows (cargo-xwin) and run with Wine.
# Catches what differs on Windows (file replacement and flushing, locks, paths) before a real Windows sees it –
# the authoritative run on a real Windows is the CI job "windows" (version tags, or started by hand).
# Needs: rustup target add x86_64-pc-windows-msvc; cargo install --locked cargo-xwin; wine.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export WINEPREFIX="${WINEPREFIX:-$PWD/target/wine}" WINEDEBUG=-all
export WINEDLLOVERRIDES="mscoree,mshtml="   # no Mono/Gecko: Wine would wait for a dialog nobody sees
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER=wine
[[ -d $WINEPREFIX ]] || wine wineboot -i >/dev/null 2>&1
cargo xwin test --quiet --target x86_64-pc-windows-msvc -p dienstwerk-core -p dienstwerk-pdf -p dienstwerk-cli "$@"
