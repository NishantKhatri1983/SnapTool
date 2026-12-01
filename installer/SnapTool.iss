; Inno Setup script for SnapTool. Build with installer\build.ps1 (it publishes the exe first).
; Always installs per user (no admin rights needed), so SnapTool can update itself silently without a UAC prompt.

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef PublishDir
  #define PublishDir "..\bin\publish"
#endif

#define AppName "SnapTool"
#define AppExe "SnapTool.exe"
#define AppUrl "https://github.com/NishantKhatri1983/SnapTool"
#define DotNetUrl "https://dotnet.microsoft.com/download/dotnet/10.0"

[Setup]
; Keep this AppId for every future version so upgrades replace the installed copy.
AppId={{2E22694F-9E4F-40B0-A149-FA06DEB70AF6}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=NishantKhatri1983
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\snaptool.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
; A running SnapTool is closed through Windows' Restart Manager. (No AppMutex: it would stop a silent install with a dialog
; while SnapTool, updating itself, is still shutting down. InitializeSetup below waits for that instead.)
CloseApplications=yes
OutputDir=..\bin\installer
OutputBaseFilename=SnapTool-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}

[Tasks]
Name: "autostart"; Description: "Start SnapTool when I sign in to Windows"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#PublishDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value SnapTool itself writes when "Start with Windows" is ticked in its menu.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "SnapTool"; \
  ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Start SnapTool now"; Flags: nowait postinstall skipifsilent
; Silent installs (SnapTool updating itself) restart the program, telling it to say so.
Filename: "{app}\{#AppExe}"; Parameters: "--quiet --updated"; Flags: nowait; Check: WizardSilent

[Code]
// SnapTool targets .NET 8 and rolls forward to newer versions, so any .NET Desktop Runtime (x64) from 8 up works.
// .NET 8 and 9 are out of support since November 2026, so a missing runtime is pointed at .NET 10 (long-term support).
function HasDesktopRuntime(Root: String): Boolean;
var
  FindRec: TFindRec;
  Major: Integer;
begin
  Result := False;
  if FindFirst(Root + '\dotnet\shared\Microsoft.WindowsDesktop.App\*', FindRec) then
  try
    repeat
      if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0) and (FindRec.Name <> '.') and (FindRec.Name <> '..') then
      begin
        Major := StrToIntDef(Copy(FindRec.Name, 1, Pos('.', FindRec.Name + '.') - 1), 0);
        if Major >= 8 then Result := True;
      end;
    until Result or not FindNext(FindRec);
  finally
    FindClose(FindRec);
  end;
end;

function InitializeSetup(): Boolean;
var
  ErrorCode, Waited: Integer;
begin
  Result := True;
  // SnapTool updating itself starts this setup and then exits; give it a moment to let go of its single-instance lock.
  if WizardSilent then
  begin
    Waited := 0;
    while CheckForMutexes('Local\SnapTool.SingleInstance') and (Waited < 30000) do
    begin
      Sleep(250);
      Waited := Waited + 250;
    end;
  end;
  // Versions before 1.3.0 could be installed for all users (Program Files). Two copies would fight over the same settings
  // and shortcuts, so ask for the old one to be removed first (Settings > Apps > SnapTool > Uninstall; settings are kept).
  if not WizardSilent and RegKeyExists(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{2E22694F-9E4F-40B0-A149-FA06DEB70AF6}_is1') then
    if MsgBox('An older all-users copy of SnapTool is installed on this PC.' + #13#10#13#10 +
              'SnapTool now installs just for you, which lets it update itself without administrator prompts. ' +
              'Please uninstall the old copy first (Windows Settings > Apps > SnapTool; your settings and captures are kept), then run this setup again.' + #13#10#13#10 +
              'Continue anyway?', mbConfirmation, MB_YESNO) = IDNO then
    begin
      Result := False;
      Exit;
    end;
  if HasDesktopRuntime(ExpandConstant('{commonpf64}')) then Exit;
  if MsgBox('SnapTool needs the Microsoft .NET Desktop Runtime 10 (x64), which isn''t installed on this PC.' + #13#10#13#10 +
            'Open the download page now? On that page, choose ".NET Desktop Runtime" > Windows "x64" and install it. ' +
            'SnapTool will be installed either way, and starts once the runtime is there.',
            mbConfirmation, MB_YESNO) = IDYES then
    ShellExec('open', '{#DotNetUrl}', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  // SnapTool can switch "Start with Windows" on by itself too; remove that entry if it points at this copy.
  if CurUninstallStep = usPostUninstall then
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'SnapTool', Value) then
      if Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Value)) > 0 then
        RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'SnapTool');
end;
