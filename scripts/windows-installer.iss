; The Windows installer: one file for both kinds of processor, installed for
; the person running it, so it never asks for administrator rights.
;
;   ISCC /DVersion=1.2.3 /DX64=path\to\x64.exe /DArm64=path\to\arm64.exe scripts\windows-installer.iss

[Setup]
AppId={{B1A81190-3BC1-47CA-A414-8E95C9B65798}
AppName=EdgeMon
AppVersion={#Version}
AppVerName=EdgeMon {#Version}
AppPublisher=EdgeMon
AppPublisherURL=https://github.com/ItsJizzle/edgemon
DefaultDirName={autopf}\EdgeMon
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
DisableDirPage=yes
ArchitecturesAllowed=x64compatible or arm64
ArchitecturesInstallIn64BitMode=x64compatible or arm64
MinVersion=10.0.17763
OutputBaseFilename=EdgeMon-Setup
SetupIconFile=..\assets\EdgeMon.ico
UninstallDisplayIcon={app}\EdgeMon.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=no

[Files]
Source: "{#X64}"; DestDir: "{app}"; DestName: "EdgeMon.exe"; Check: not IsArm64; Flags: ignoreversion
Source: "{#Arm64}"; DestDir: "{app}"; DestName: "EdgeMon.exe"; Check: IsArm64; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\EdgeMon"; Filename: "{app}\EdgeMon.exe"
Name: "{autoprograms}\EdgeMon problem report"; Filename: "{app}\EdgeMon.exe"; Parameters: "--report"

[Registry]
; "Start when you log in" is switched on inside the app; uninstalling undoes it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "EdgeMon"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\EdgeMon.exe"; Description: "Start EdgeMon now"; Flags: nowait postinstall skipifsilent

[Code]
// Ask a running copy to close, so its file can be replaced or removed.
procedure CloseRunning(Folder: String);
var
  Code: Integer;
begin
  if FileExists(Folder + '\EdgeMon.exe') then
  begin
    Exec(Folder + '\EdgeMon.exe', '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Sleep(1500);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseRunning(ExpandConstant('{app}'));
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  CloseRunning(ExpandConstant('{app}'));
  Result := True;
end;
