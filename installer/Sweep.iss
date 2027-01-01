;  Installer of Sweep. GitHub Actions compiles it:
;      ISCC.exe /DAppVersion=2.0.0 /DNumbers=2.0.0 installer\Sweep.iss
;  The AppId, the folder and the task names are those of Sweep 1.x, so 2.0 is an update of it.
#define AppName "Sweep"

[Setup]
AppId={{7E2C1C3A-5B61-4C7B-9D1E-0A7A1F2B3C4D}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Sweep
AppPublisherURL=https://github.com/drakedog-dev/sweep
AppSupportURL=https://github.com/drakedog-dev/sweep/issues
AppUpdatesURL=https://github.com/drakedog-dev/sweep/releases/latest
AppCopyright=Copyright (c) 2026 The Sweep authors. MIT License.
VersionInfoVersion={#Numbers}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#Numbers}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
UninstallDisplayIcon={app}\Sweep.exe
UninstallDisplayName={#AppName}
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
; Sweep is asked to close by CloseSweep below. This is for Sweep 1.x and for whatever else holds the file
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
; Sweep 1.x was a folder of Python and Qt files, 2.0 is one program
Type: filesandordirs; Name: "{app}\_internal"
Type: files; Name: "{app}\sweep.ico"
Type: files; Name: "{app}\README.md"
Type: files; Name: "{group}\Uninstall {#AppName}.lnk"

[Files]
Source: "..\target\release\sweep.exe"; DestDir: "{app}"; DestName: "Sweep.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\Sweep.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\Sweep.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Sweep.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent shellexec
; An update started inside Sweep opens it again
Filename: "{app}\Sweep.exe"; Flags: nowait shellexec; Check: OpenAgain

[UninstallRun]
; Scheduled tasks of Guard and of the weekly cleaning go together with Sweep. Quarantine and backups stay
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""Sweep Guard"" /F"; Flags: runhidden; RunOnceId: "DelGuardTask"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""Sweep Auto Clean"" /F"; Flags: runhidden; RunOnceId: "DelAutoTask"

[Code]
const
  WM_CLOSE = 16;

{ Asks the open Sweep to close and waits for it: files on their way to quarantine get there first. Windows could do that
  too, but it closes everything that has the file open at that moment, be it only to look at it }
procedure CloseSweep;
var
  Window: HWND;
  N: Integer;
begin
  for N := 0 to 150 do
  begin
    Window := FindWindowByClassName('SweepTray');
    if Window = 0 then
      Window := FindWindowByClassName('SweepEars');
    if Window = 0 then
      Break;
    if N mod 25 = 0 then
      PostMessage(Window, WM_CLOSE, 0, 0);
    Sleep(200);
  end;
  if N > 0 then
    Sleep(300);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseSweep;
  Result := '';
end;

{ Explorer reads the shortcuts of the Start menu now and then, and a file that is being read stays }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Old: String;
  N: Integer;
begin
  if CurStep <> ssPostInstall then
    Exit;
  Old := ExpandConstant('{group}\Uninstall {#AppName}.lnk');
  for N := 1 to 20 do
  begin
    if not FileExists(Old) or DeleteFile(Old) then
      Break;
    Sleep(250);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    CloseSweep;
end;

function OpenAgain: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
