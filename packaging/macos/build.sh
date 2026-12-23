#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds dist/HomeSense-<version>.dmg on a Mac. NOT YET TESTED.
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release
BIN="${CARGO_TARGET_DIR:-target}/release"
W=$(mktemp -d)
APP="$W/HomeSense.app/Contents"
mkdir -p "$APP/MacOS" dist
cp "$BIN/home-awareness" "$BIN/home-sensor" "$APP/MacOS/"
cat >"$APP/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>home-awareness</string>
  <key>CFBundleIdentifier</key><string>local.homesense.app</string>
  <key>CFBundleName</key><string>HomeSense</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Measures echoes of quiet ultrasound to sense movement.</string>
  <key>NSLocationWhenInUseUsageDescription</key><string>macOS requires this to read Wi-Fi network information.</string>
  <key>NSLocalNetworkUsageDescription</key><string>Shares encrypted Wi-Fi summaries with your own linked devices.</string>
</dict></plist>
PLIST
codesign --force --deep -s - "$W/HomeSense.app"
hdiutil create -volname HomeSense -srcfolder "$W" -ov -format UDZO "dist/HomeSense-$VERSION.dmg"
rm -rf "$W"
