#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds .tar.gz, .deb and (if appimagetool is available) .AppImage into dist/.
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(dpkg --print-architecture 2>/dev/null || echo amd64)
cargo build --release
BIN="${CARGO_TARGET_DIR:-target}/release"
P=packaging/linux
mkdir -p dist
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT

stage() { # $1 = directory that becomes /usr
    install -Dm755 "$BIN/home-awareness" "$1/bin/home-awareness"
    install -Dm755 "$BIN/home-sensor" "$1/bin/home-sensor"
    install -Dm644 $P/home-awareness.desktop "$1/share/applications/home-awareness.desktop"
    install -Dm644 $P/home-awareness.png "$1/share/icons/hicolor/256x256/apps/home-awareness.png"
    install -Dm644 LICENSE "$1/share/doc/home-awareness/LICENSE"
    install -Dm644 NOTICE "$1/share/doc/home-awareness/NOTICE"
    install -Dm644 docs/SENSOR.md "$1/share/doc/home-awareness/SENSOR.md"
}

T="$W/HomeSense-$VERSION-linux-$ARCH"
stage "$T"
tar -C "$W" -czf "dist/$(basename "$T").tar.gz" "$(basename "$T")"

D="$W/deb"
stage "$D/usr"
mkdir -p "$D/DEBIAN"
cat >"$D/DEBIAN/control" <<CONTROL
Package: home-awareness
Version: $VERSION
Architecture: $ARCH
Maintainer: HomeSense <noreply@example.invalid>
Depends: libc6, libasound2t64 | libasound2, libdbus-1-3, libgl1, libx11-6, libxkbcommon0, libxkbcommon-x11-0, iw | network-manager
Recommends: gnome-keyring | kwalletmanager
Section: utils
Priority: optional
Description: Movement sensing for your own home using Wi-Fi and sound
 All data stays on your devices. Includes the home-sensor program.
CONTROL
dpkg-deb --root-owner-group --build "$D" "dist/home-awareness_${VERSION}_$ARCH.deb" >/dev/null

TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [ -n "$TOOL" ]; then
    A="$W/AppDir"
    stage "$A/usr"
    cp $P/home-awareness.desktop $P/home-awareness.png "$A/"
    printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/bin/home-awareness" "$@"\n' >"$A/AppRun"
    chmod +x "$A/AppRun"
    ARCH=x86_64 "$TOOL" "$A" "dist/HomeSense-$VERSION-x86_64.AppImage" >/dev/null
else
    echo "appimagetool not found: skipping the AppImage"
fi
ls -l dist
