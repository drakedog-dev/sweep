;  Installer of Sweep 2.0 while it is not released. It lives next to Sweep 1.x: another name, another folder.
;      ISCC.exe /DAppVersion=2.0.0-alpha.1 /DNumbers=2.0.0.1 rust\installer\Sweep.iss
#define AppName "Sweep Beta"

[Setup]
AppId={{3B0E6A52-9A0C-4E1D-8C57-6E1F0B7D2A91}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Alex (Drakedog)
AppPublisherURL=https://github.com/drakedog-dev/sweep
AppCopyright=Copyright (c) 2026 Alex (Drakedog). MIT License.
VersionInfoVersion={#Numbers}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#Numbers}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
UninstallDisplayIcon={app}\Sweep.exe
OutputDir=..\target\installer
OutputBaseFilename=Sweep-Setup-{#AppVersion}
SetupIconFile=..\app\sweep.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
DisableWelcomePage=yes
; A window that is open closes by itself; files on their way to quarantine get there first
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\sweep.exe"; DestDir: "{app}"; DestName: "Sweep.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\Sweep.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\Sweep.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Sweep.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent shellexec
; An update started inside Sweep opens it again
Filename: "{app}\Sweep.exe"; Flags: nowait shellexec; Check: OpenAgain

[UninstallRun]
; Scheduled tasks of Guard and of the weekly cleaning go together with Sweep. Quarantine and backups stay
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""{#AppName} Guard"" /F"; Flags: runhidden; RunOnceId: "Guard"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""{#AppName} Auto Clean"" /F"; Flags: runhidden; RunOnceId: "Weekly"

[Code]
function OpenAgain: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
