; Native, per-user setup. All dependencies are detected before installation.
#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef SourceDir
  #error SourceDir is required
#endif
#ifndef FileVersion
  #error FileVersion is required
#endif
#ifndef OutputDir
  #error OutputDir is required
#endif

[Setup]
AppId=TerminatorWorkspace
AppName=Terminator
AppVersion={#AppVersion}
VersionInfoVersion={#FileVersion}
AppPublisher=Terminator
AppPublisherURL=https://github.com/aiman2039/terminator
DefaultDirName={localappdata}\Programs\Terminator
DefaultGroupName=Terminator
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=terminator-windows-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
DisableWelcomePage=no
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\terminator.exe
CloseApplications=yes
CloseApplicationsFilter=terminator.exe
RestartApplications=no
ChangesEnvironment=yes
SetupLogging=yes
LicenseFile=..\..\LICENSE

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "dependencies.ps1"; Flags: dontcopy

[Icons]
Name: "{group}\Terminator"; Filename: "{app}\terminator.exe"; WorkingDir: "{%USERPROFILE}"
Name: "{autodesktop}\Terminator"; Filename: "{app}\terminator.exe"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Run]
Filename: "{app}\terminator.exe"; Description: "Open Terminator"; Flags: nowait postinstall skipifsilent; Check: NotUpdate
Filename: "{app}\terminator.exe"; Flags: nowait; Check: IsUpdate

[Code]
var
  DependenciesPage: TInputOptionWizardPage;
  DependencyProgress: TOutputProgressWizardPage;
  Components: array[0..3] of String;
  Names: array[0..3] of String;
  Missing: array[0..3] of Boolean;
  RecheckButton: TNewButton;

function SetEnvironmentVariable(lpName, lpValue: String): Boolean;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';
function ExpandEnvironmentStrings(lpSrc, lpDst: String; nSize: Cardinal): Cardinal;
  external 'ExpandEnvironmentStringsW@kernel32.dll stdcall';

function ExpandedPath(Value: String): String;
var
  Size: Cardinal;
begin
  SetLength(Result, 32767);
  Size := ExpandEnvironmentStrings(Value, Result, 32767);
  if (Size > 0) and (Size <= 32767) then SetLength(Result, Size - 1)
  else Result := Value;
end;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') <> '0';
end;

function NotUpdate: Boolean;
begin
  Result := not IsUpdate;
end;

function RunDependency(Action: String; Index: Integer): Boolean;
var
  Code: Integer;
  Args: String;
begin
  Args := '-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' +
    ExpandConstant('{tmp}\dependencies.ps1') + '" -Action ' + Action +
    ' -Component ' + Components[Index] + ' -LogPath "' +
    ExpandConstant('{tmp}\terminator-') + Components[Index] + '.log"';
  Result := Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    Args, '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := Result and (Code = 0);
end;

procedure CheckDependencies(Initial: Boolean);
var
  I: Integer;
  Status: String;
begin
  DependencyProgress.SetText('Checking installed tools...', '');
  DependencyProgress.Show;
  try
    for I := 0 to 3 do begin
      DependencyProgress.SetText('Checking ' + Names[I] + '...', 'Step ' + IntToStr(I + 1) + ' of 4');
      DependencyProgress.SetProgress(I, 4);
      Missing[I] := not RunDependency('Check', I);
      if Missing[I] then Status := ' - needs setup' else Status := ' - installed';
      DependenciesPage.CheckListBox.ItemCaption[I] := Names[I] + Status;
      if not Missing[I] then DependenciesPage.Values[I] := False
      else if Initial then DependenciesPage.Values[I] :=
        GetPreviousData('Dependency' + Components[I], '1') <> '0';
      DependenciesPage.CheckListBox.ItemEnabled[I] := Missing[I];
    end;
  finally
    DependencyProgress.Hide;
  end;
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
var
  I: Integer;
  Value: String;
begin
  for I := 0 to 3 do begin
    if DependenciesPage.Values[I] then Value := '1' else Value := '0';
    SetPreviousData(PreviousDataKey, 'Dependency' + Components[I], Value);
  end;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo,
  MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
var
  I: Integer;
  Tools: String;
begin
  Tools := '';
  for I := 0 to 3 do
    if DependenciesPage.Values[I] then Tools := Tools + Space + Names[I] + NewLine;
  if Tools = '' then Tools := Space + 'No additional tools. Keep installed tools.' + NewLine;
  Result := MemoDirInfo + NewLine + NewLine + 'Tools to install:' + NewLine + Tools;
  if MemoTasksInfo <> '' then Result := Result + NewLine + MemoTasksInfo;
end;

procedure RecheckDependencies(Sender: TObject);
begin
  CheckDependencies(False);
end;

procedure InitializeWizard;
var
  I: Integer;
begin
  Components[0] := 'PowerShell'; Names[0] := 'PowerShell 7 - recommended shell';
  Components[1] := 'Git'; Names[1] := 'Git for Windows and Git Bash';
  Components[2] := 'Neovim'; Names[2] := 'Neovim 0.10 or later - external editor and CodeDiff';
  Components[3] := 'WebView2'; Names[3] := 'Microsoft Edge WebView2 - browser tabs';
  DependenciesPage := CreateInputOptionPage(wpSelectDir,
    'Set up tools', 'Choose the missing tools to install',
    'Setup checks each tool and keeps tools that are already installed. ' +
    'Selected tools are installed with Microsoft WinGet. Internet access is needed. ' +
    'A tool installer can request administrator access. You can clear a tool to install it later.',
    False, False);
  for I := 0 to 3 do DependenciesPage.Add(Names[I]);
  DependenciesPage.CheckListBox.Height := DependenciesPage.CheckListBox.Height - ScaleY(38);
  RecheckButton := TNewButton.Create(WizardForm);
  RecheckButton.Parent := DependenciesPage.Surface;
  RecheckButton.Caption := 'Check again';
  RecheckButton.SetBounds(0, DependenciesPage.SurfaceHeight - ScaleY(28), ScaleX(100), ScaleY(25));
  RecheckButton.OnClick := @RecheckDependencies;
  DependencyProgress := CreateOutputProgressPage('Set up tools', 'Please wait while Setup checks or installs tools.');
  ExtractTemporaryFile('dependencies.ps1');
  CheckDependencies(True);
  { CI and offline users can explicitly skip shared-tool installation. }
  if ExpandConstant('{param:DEPENDENCIES|selected}') = 'none' then
    for I := 0 to 3 do DependenciesPage.Values[I] := False;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  I: Integer;
  Choice: Integer;
  MachinePath, UserPath: String;
begin
  Result := '';
  DependencyProgress.Show;
  try
    for I := 0 to 3 do begin
      if DependenciesPage.Values[I] then begin
        DependencyProgress.SetText('Installing ' + Names[I] + '...', 'Step ' + IntToStr(I + 1) + ' of 4');
        DependencyProgress.SetProgress(I, 4);
        while not RunDependency('Install', I) do begin
          Choice := SuppressibleMsgBox('Could not install ' + Names[I] + '.' + #13#10 +
            'Check your network connection and the log: ' + ExpandConstant('{tmp}\terminator-') +
            Components[I] + '.log' + #13#10 +
            'If WinGet is missing, install App Installer from Microsoft Store. ' +
            'You can also install the tool yourself, then select Retry.', mbError, MB_RETRYCANCEL, IDCANCEL);
          if Choice <> IDRETRY then begin
            Result := 'Tool setup did not finish. Select Back to change the selected tools, or retry the installation.';
            Exit;
          end;
        end;
      end;
    end;
    { New tools must be visible to the app started by this installer. }
    RegQueryStringValue(HKLM64, 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment', 'Path', MachinePath);
    RegQueryStringValue(HKCU, 'Environment', 'Path', UserPath);
    SetEnvironmentVariable('PATH', ExpandedPath(MachinePath + ';' + UserPath) + ';' + GetEnv('PATH'));
  finally
    DependencyProgress.Hide;
  end;
end;
