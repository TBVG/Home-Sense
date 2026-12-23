; SPDX-License-Identifier: AGPL-3.0-or-later
; makensis -DBIN=<folder with the .exe files> -DOUT=<installer path> -DVERSION=<x.y.z> installer.nsi
Unicode true
!include "MUI2.nsh"
Name "HomeSense"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\HomeSense"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\HomeSense"
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section
  SetOutPath "$INSTDIR"
  File "${BIN}\home-awareness.exe"
  File "${BIN}\home-sensor.exe"
  File "..\..\LICENSE"
  File "..\..\NOTICE"
  File "..\..\docs\SENSOR.md"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\HomeSense.lnk" "$INSTDIR\home-awareness.exe"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "HomeSense"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

; your maps in AppData are left in place; use "Delete all data" in the app first to remove them
Section "Uninstall"
  Delete "$INSTDIR\home-awareness.exe"
  Delete "$INSTDIR\home-sensor.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\SENSOR.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\HomeSense.lnk"
  DeleteRegKey HKCU "${UNINST}"
SectionEnd
