; Per-user installer: no admin rights needed. Build with build.ps1.
#ifndef SrcExe
  #define SrcExe "target\release\presence-beacon.exe"
#endif
#ifndef AppVersion
  #error Build with build.ps1, which passes the version from Cargo.toml
#endif

[Setup]
AppId={{7C1B6E2A-4F0D-4B8E-9A51-3D2F6C8B1E47}
AppName=Presence Beacon
AppVersion={#AppVersion}
AppPublisher=Presence Beacon
DefaultDirName={localappdata}\Programs\PresenceBeacon
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=PresenceBeaconSetup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=no
UninstallDisplayIcon={app}\presence-beacon.exe

[Languages]
; Setup picks the Windows display language and falls back to the first entry.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Files]
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SrcExe}"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Version 1.0 was called "Teams Busylight" and shares this AppId and folder.
Type: files; Name: "{app}\teams-busylight.exe"
Type: filesandordirs; Name: "{localappdata}\TeamsBusylight"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "TeamsBusylight"; Flags: deletevalue
; Start with Windows (current user). Updates leave the user's choice alone.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "PresenceBeacon"; ValueData: """{app}\presence-beacon.exe"""; Flags: uninsdeletevalue; Check: IsFirstInstall

[Run]
Filename: "{app}\presence-beacon.exe"; Description: "{cm:LaunchProgram,Presence Beacon}"; Flags: nowait postinstall

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM presence-beacon.exe"; Flags: runhidden; RunOnceId: "StopApp"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\PresenceBeacon"

[Code]
var
  FirstInstall: Boolean;

function InitializeSetup: Boolean;
begin
  FirstInstall := not RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{7C1B6E2A-4F0D-4B8E-9A51-3D2F6C8B1E47}_is1');
  Result := True;
end;

function IsFirstInstall: Boolean;
begin
  Result := FirstInstall;
end;

// Stop running copies so an upgrade can replace the exe.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM presence-beacon.exe /IM teams-busylight.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
