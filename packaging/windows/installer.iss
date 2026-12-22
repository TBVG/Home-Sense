; Inno Setup script. Built by the release workflow: iscc /DAppVersion=1.2.3 packaging\windows\installer.iss
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
[Setup]
AppName=Home Awareness
AppVersion={#AppVersion}
DefaultDirName={autopf}\Home Awareness
DefaultGroupName=Home Awareness
OutputDir=..\..\dist
OutputBaseFilename=Home-Awareness-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
PrivilegesRequired=lowest
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\home-awareness.exe

[Files]
Source: "..\..\target\release\home-awareness.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\home-sensor.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\docs\SENSOR.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Home Awareness"; Filename: "{app}\home-awareness.exe"
Name: "{autodesktop}\Home Awareness"; Filename: "{app}\home-awareness.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Run]
Filename: "{app}\home-awareness.exe"; Description: "Start Home Awareness"; Flags: nowait postinstall skipifsilent
