; Built by GitHub Actions: iscc /DAppVersion=0.1.0 installer\hush.iss

#ifndef AppVersion
  #error Pass the version with /DAppVersion=...
#endif

[Setup]
; Identifies the app across versions. Never change it.
AppId={{4A3B9D2F-F7B6-46B1-88B6-37D693E194D6}
AppName=Hush
AppVersion={#AppVersion}
AppPublisher=Phuc To
AppPublisherURL=https://github.com/hiphuctoday/hush
AppSupportURL=https://github.com/hiphuctoday/hush/issues
; Installs for the current user only, without administrator rights.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Hush
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
WizardStyle=modern
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\hush.exe
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Hush-Setup-{#AppVersion}

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\hush.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY-LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Hush"; Filename: "{app}\hush.exe"
Name: "{autodesktop}\Hush"; Filename: "{app}\hush.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\hush.exe"; Description: "{cm:LaunchProgram,Hush}"; Flags: nowait postinstall skipifsilent
; The app updates itself with /SILENT /RELAUNCH=1 and expects to be reopened.
Filename: "{app}\hush.exe"; Flags: nowait; Check: IsUpdate

; Uninstalling keeps the hotkey saved in %APPDATA%\Hush.

[Code]
const
  WM_CLOSE = $0010;
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

{ Hush has no visible window to close, so ask it to quit. It unmutes the game first. }
function CloseHush: Boolean;
var
  Window: HWND;
  Tries: Integer;
begin
  Window := FindWindowByClassName('HushMain');
  if Window <> 0 then
    PostMessage(Window, WM_CLOSE, 0, 0);
  for Tries := 1 to 50 do
  begin
    if not CheckForMutexes('Local\HushValorantMute') then
      break;
    Sleep(100);
  end;
  Result := not CheckForMutexes('Local\HushValorantMute');
end;

function IsUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if CloseHush then
    Result := ''
  else
    Result := 'Hush is still running. Quit it from its tray icon, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseHush;
  if not Result then
    SuppressibleMsgBox('Hush is still running. Quit it from its tray icon, then try again.',
      mbError, MB_OK, IDOK);
end;

{ Removes "Start with Windows", unless it belongs to a copy in another folder. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if (CurUninstallStep = usUninstall)
    and RegQueryStringValue(HKCU, RunKey, 'Hush', Command)
    and (CompareText(Command, '"' + ExpandConstant('{app}\hush.exe') + '"') = 0) then
    RegDeleteValue(HKCU, RunKey, 'Hush');
end;
