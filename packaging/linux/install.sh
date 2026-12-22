#!/bin/sh
# Installs Home Awareness for the current user. No administrator rights needed.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
bin="${HOME}/.local/bin"
apps="${HOME}/.local/share/applications"
mkdir -p "$bin" "$apps"
install -m 755 "$here/home-awareness" "$bin/home-awareness"
if [ -f "$here/home-sensor" ]; then
  install -m 755 "$here/home-sensor" "$bin/home-sensor"
fi
sed "s#^Exec=.*#Exec=$bin/home-awareness#" "$here/home-awareness.desktop" > "$apps/home-awareness.desktop"
echo "Installed to $bin. Start it from your applications menu, or run: home-awareness"
case ":$PATH:" in
  *":$bin:"*) ;;
  *) echo "Note: $bin is not in your PATH. Add it to run the programs by name." ;;
esac
