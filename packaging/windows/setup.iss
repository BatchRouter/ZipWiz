#if Ver < EncodeVer(6, 6, 0)
  #error ZipWiz requires Inno Setup 6.6 or later.
#endif

[Setup]
AppId={{1F31D345-FB24-4C5C-B1C6-6D25FD874CF1}
AppName=ZipWiz
AppVersion={#Version}
AppPublisher=BatchRouter
AppPublisherURL=https://batchrouter.com/
AppSupportURL=https://github.com/BatchRouter/ZipWiz/issues
AppUpdatesURL=https://github.com/BatchRouter/ZipWiz/releases
DefaultDirName={localappdata}\Programs\ZipWiz
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\zipwiz-desktop.exe
PrivilegesRequired=lowest
ArchitecturesAllowed={#NativeArch}
ArchitecturesInstallIn64BitMode={#NativeArch}
ChangesEnvironment=yes
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
SetupIconFile={#PayloadDir}\zipwiz.ico
OutputDir={#DistDir}
OutputBaseFilename=zipwiz-windows-{#Arch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\ZipWiz"; Filename: "{app}\zipwiz-desktop.exe"; IconFilename: "{app}\zipwiz.ico"; WorkingDir: "{app}"; AppUserModelID: "com.batchrouter.ZipWiz"

[Run]
Filename: "{app}\zipwiz-desktop.exe"; Description: "Open ZipWiz"; Flags: nowait postinstall skipifsilent

[Registry]
Root: HKCU; Subkey: "Software\Classes\.zwz\OpenWithProgids"; ValueType: string; ValueName: "BatchRouter.ZipWiz.Archive"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\BatchRouter.ZipWiz.Archive"; ValueType: string; ValueData: "ZipWiz archive"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\BatchRouter.ZipWiz.Archive\DefaultIcon"; ValueType: string; ValueData: "{app}\zipwiz.ico"
Root: HKCU; Subkey: "Software\Classes\BatchRouter.ZipWiz.Archive\shell\open\command"; ValueType: string; ValueData: """{app}\zipwiz-desktop.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\*\shell\ZipWiz.Compress"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Compress with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\*\shell\ZipWiz.Compress"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\*\shell\ZipWiz.Compress\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --compress ""%1"""
Root: HKCU; Subkey: "Software\Classes\Directory\shell\ZipWiz.Compress"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Compress with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\ZipWiz.Compress"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\Directory\shell\ZipWiz.Compress\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --compress ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zwz\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zwz\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zwz\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zip\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zip\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.zip\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.7z\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.7z\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.7z\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.rar\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.rar\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.rar\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.cab\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.cab\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.cab\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.iso\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.iso\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.iso\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tar\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tar\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tar\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tgz\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Extract with ZipWiz"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tgz\shell\ZipWiz.Extract"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.tgz\shell\ZipWiz.Extract\command"; ValueType: string; ValueData: """{app}\zipwiz-shell.exe"" --extract ""%1"""

[Code]
const
  EnvKey = 'Environment';
  InstallKey = 'Software\ZipWiz\Installer';
  PathEntryName = 'OwnedPathEntry';
  PathAbsentName = 'OriginalPathAbsent';

function PopPathEntry(var Entries: String): String;
var
  Separator: Integer;
begin
  Separator := Pos(';', Entries);
  if Separator > 0 then begin
    Result := Copy(Entries, 1, Separator - 1);
    Delete(Entries, 1, Separator);
  end else begin
    Result := Entries;
    Entries := '';
  end;
end;

function ComparablePath(Entry: String): String;
begin
  Entry := Trim(Entry);
  if Length(Entry) >= 2 then
    if (Entry[1] = '"') and (Entry[Length(Entry)] = '"') then
      Entry := Copy(Entry, 2, Length(Entry) - 2);
  Result := RemoveBackslashUnlessRoot(Entry);
end;

procedure AddToUserPath;
var
  AppDir, UserPath, Remaining, Entry: String;
  OriginalPathAbsent: Boolean;
begin
  AppDir := ExpandConstant('{app}');
  OriginalPathAbsent := not RegValueExists(HKCU, EnvKey, 'Path');
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', UserPath) then
    UserPath := '';
  Remaining := UserPath;
  while Remaining <> '' do begin
    Entry := PopPathEntry(Remaining);
    if CompareText(ComparablePath(Entry), ComparablePath(AppDir)) = 0 then
      Exit;
  end;

  if UserPath <> '' then
    UserPath := UserPath + ';';
  if OriginalPathAbsent and
    not RegWriteDWordValue(HKCU, InstallKey, PathAbsentName, 1) then
    RaiseException('Could not record that the original user PATH was absent.');
  if not RegWriteStringValue(HKCU, InstallKey, PathEntryName, AppDir) then begin
    RegDeleteValue(HKCU, InstallKey, PathAbsentName);
    RaiseException('Could not record the ZipWiz user PATH entry.');
  end;
  if not RegWriteStringValue(HKCU, EnvKey, 'Path', UserPath + AppDir) then begin
    RegDeleteValue(HKCU, InstallKey, PathEntryName);
    RegDeleteValue(HKCU, InstallKey, PathAbsentName);
    RaiseException('Could not add ZipWiz to the user PATH.');
  end;
end;

procedure RemoveFromUserPath;
var
  AppDir, UserPath: String;
  EntryStart, EntryLength: Integer;
begin
  if not RegQueryStringValue(HKCU, InstallKey, PathEntryName, AppDir) then
    Exit;
  if RegQueryStringValue(HKCU, EnvKey, 'Path', UserPath) then begin
    EntryStart := Pos(';' + LowerCase(AppDir) + ';', ';' + LowerCase(UserPath) + ';');
    EntryLength := Length(AppDir);
    if EntryStart > 0 then begin
      if EntryStart > 1 then
        Delete(UserPath, EntryStart - 1, EntryLength + 1)
      else
        Delete(UserPath, EntryStart, EntryLength + 1);
      if (UserPath = '') and RegValueExists(HKCU, InstallKey, PathAbsentName) then begin
        if not RegDeleteValue(HKCU, EnvKey, 'Path') then
          RaiseException('Could not restore the original user environment.');
      end else if not RegWriteStringValue(HKCU, EnvKey, 'Path', UserPath) then
        RaiseException('Could not remove ZipWiz from the user PATH.');
    end;
  end;
  RegDeleteValue(HKCU, InstallKey, PathEntryName);
  RegDeleteValue(HKCU, InstallKey, PathAbsentName);
  RegDeleteKeyIfEmpty(HKCU, InstallKey);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ExistingPath: String;
begin
  Result := '';
  if Pos(';', ExpandConstant('{app}')) > 0 then
    Result := 'Install ZipWiz in a folder whose path does not contain a semicolon.'
  else if RegValueExists(HKCU, EnvKey, 'Path') and
    not RegQueryStringValue(HKCU, EnvKey, 'Path', ExistingPath) then
    Result := 'The existing user PATH is not a readable string.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then AddToUserPath;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then RemoveFromUserPath;
end;
