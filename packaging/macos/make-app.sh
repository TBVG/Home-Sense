#!/bin/sh
# Builds "Home Awareness.app" and a disk image from the release binaries.
# Usage: make-app.sh <path to home-awareness> <path to home-sensor> <version> <output folder>
set -e
bin="$1"; sensor="$2"; version="$3"; out="$4"
app="$out/Home Awareness.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/home-awareness"
chmod 755 "$app/Contents/MacOS/home-awareness"
[ -f "$sensor" ] && cp "$sensor" "$app/Contents/Resources/home-sensor"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Home Awareness</string>
<key>CFBundleDisplayName</key><string>Home Awareness</string>
<key>CFBundleIdentifier</key><string>org.home-awareness.app</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleExecutable</key><string>home-awareness</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Listens to ultrasound echoes to sense movement. Only if you turn sound on.</string>
<key>NSLocationUsageDescription</key><string>macOS requires location access to read Wi-Fi signal strength. Your location is not used or stored.</string>
</dict></plist>
PLIST
if command -v hdiutil >/dev/null 2>&1; then
  hdiutil create -volname "Home Awareness" -srcfolder "$app" -ov -format UDZO "$out/Home-Awareness-$version.dmg"
fi
echo "Built $app"
