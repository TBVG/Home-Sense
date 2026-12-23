# Installers

Run from the repository root. Output goes to `dist/`.

| System | Command | Needs | Status |
|---|---|---|---|
| Linux | `sh packaging/linux/build.sh` | dpkg-deb; `appimagetool` (or set `APPIMAGETOOL`) for the AppImage | built and run |
| Windows | `sh packaging/windows/build.sh` | NSIS, and Rust for Windows (native or `x86_64-pc-windows-gnu` with mingw-w64) | cross-built, never run on Windows |
| macOS | `sh packaging/macos/build.sh` | a Mac | never built |

Pushing a tag such as `v0.1.0` runs `.github/workflows/release.yml` (not yet run). Nothing is code-signed, so
Windows and macOS will warn on first start.

The Linux app needs a system keychain (GNOME Keyring or KWallet), or it shows "Secure storage unavailable".
