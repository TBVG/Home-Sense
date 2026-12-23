#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds dist/HomeSense-Setup.exe. On Linux set TARGET=x86_64-pc-windows-gnu to cross-compile.
set -eu
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
T="${CARGO_TARGET_DIR:-target}"
if [ -n "${TARGET:-}" ]; then
    cargo build --release --target "$TARGET" "$@"
    BIN="$T/$TARGET/release"
else
    cargo build --release
    BIN="$T/release"
fi
BIN=$(cd "$BIN" && pwd)
mkdir -p dist
OUT="$ROOT/dist/HomeSense-Setup.exe"
if command -v cygpath >/dev/null; then BIN=$(cygpath -w "$BIN"); OUT=$(cygpath -w "$OUT"); fi
MSYS2_ARG_CONV_EXCL='*' makensis -V2 "-DBIN=$BIN" "-DOUT=$OUT" "-DVERSION=$VERSION" packaging/windows/installer.nsi
ls -l dist
