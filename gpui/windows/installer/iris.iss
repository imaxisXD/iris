; Iris for Windows: a per-user installer (no administrator prompt), as Zed's. Built by CI with
;   ISCC.exe /DBundle=<folder> /DVersion=<x.y.z> /DOut=<folder> [/DArch=arm64] iris.iss
; Arch is x64 (the default: Iris-Setup-x64.exe, which Windows on ARM also runs, emulated) or
; arm64 (Iris-Setup-arm64.exe, native, for Windows 11 on ARM only). The bundle must be of the
; same architecture throughout (bundle.ps1 -Arch checks every file).
; The bundle is iris.exe beside the helper (bundle.ps1), all in one folder: iris-brain.exe,
; Swift's runtime, llama.cpp's DLLs (it runs inside iris-brain.exe) and Microsoft's C++ runtime.
; Updates run this silently from Iris (update_win.rs), which opens Iris again itself afterwards.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#if Arch == "arm64"
  #define Allowed "arm64"
  ; Windows 11: the first Windows on ARM this build is for.
  #define MinWindows "10.0.22000"
#elif Arch == "x64"
  #define Allowed "x64compatible"
  #define MinWindows "10.0.17763"
#else
  #error Arch must be x64 or arm64
#endif

[Setup]
; Never change AppId: Windows knows Iris by it, for updates and for uninstalling.
AppId={{E90833F5-BB4D-40A5-8000-F0B8D74BD218}
AppName=Iris
AppVersion={#Version}
AppVerName=Iris {#Version}
AppPublisher=Iris
VersionInfoVersion={#Version}
VersionInfoProductName=Iris
DefaultDirName={code:DefaultIrisDir}
DisableDirPage=no
UsePreviousAppDir=yes
AllowUNCPath=no
DirExistsWarning=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#Allowed}
ArchitecturesInstallIn64BitMode={#Allowed}
MinVersion={#MinWindows}
OutputDir={#Out}
OutputBaseFilename=Iris-Setup-{#Arch}
SetupIconFile=..\res\iris.ico
UninstallDisplayIcon={app}\iris.exe
UninstallDisplayName=Iris
; Iris or its brain still running (or, updating an older Iris, its model server): closed first
; (an update quits Iris itself).
CloseApplications=force
RestartApplications=no
WizardStyle=modern
; Only the disposable installer built inside a test VM trades size for lower memory use.
#ifdef IrisVerify
Compression=lzma2/fast
#else
Compression=lzma2/ultra64
#endif
SolidCompression=yes

[Messages]
; The folder page in plain words (Inno's own say "UNC share" and "does not exist").
WizardSelectDir=Choose a folder
SelectDirLabel3=Iris will be installed in this folder.
SelectDirBrowseLabel=To put it in another folder or on another drive, click Browse.
InvalidPath=Type the whole path, starting with a drive letter, like D:\Iris.
InvalidDrive=That drive isn't connected. Choose another folder.
CannotInstallToUNCPath=Iris can't be installed on a network path. Choose a folder on a drive in this PC.
CannotInstallToNetworkDrive=Iris can't be installed on a network drive. Choose a folder on a drive in this PC.

[Files]
; Check for name collisions before reusing a remembered folder after uninstall.
Source: "{#Bundle}\iris-files.txt"; Flags: dontcopy
Source: "{#Bundle}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{userprograms}\Iris"; Filename: "{app}\iris.exe"

[Run]
; After an install by hand, open Iris. An update opens it itself (it must reopen even when the
; installer fails).
Filename: "{app}\iris.exe"; Description: "Open Iris"; Flags: nowait postinstall skipifsilent

[Registry]
; Open at login: removed with Iris (Iris writes it when the switch is on).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Iris"; ValueType: none; Flags: uninsdeletevalue dontcreatekey

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM iris.exe /T"; Flags: runhidden; RunOnceId: "StopIris"

[Code]
const
  DRIVE_UNKNOWN     = 0;
  DRIVE_NO_ROOT_DIR = 1;
  DRIVE_REMOVABLE   = 2;
  DRIVE_FIXED       = 3;
  DRIVE_REMOTE      = 4;
  DRIVE_CDROM       = 5;
  ATTR_DIRECTORY    = $10;
  ATTR_REPARSE      = $400;
  UNINST_SUBKEY     = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{E90833F5-BB4D-40A5-8000-F0B8D74BD218}_is1';
  RUN_SUBKEY        = 'Software\Microsoft\Windows\CurrentVersion\Run';
  IRIS_REG_SUBKEY   = 'Software\Iris';

var
  PrevInstallDir: String;
  PrevInstallRawDir: String;
  PrevInstallVolume: String;
  PreviousFiles: TArrayOfString;

function GetDriveTypeW(lpRootPathName: String): UINT;
  external 'GetDriveTypeW@kernel32.dll stdcall';

function GetLogicalDrives(): LongWord;
  external 'GetLogicalDrives@kernel32.dll stdcall';

function GetTempFileNameW(Dir, Prefix: String; Unique: UINT; FileName: String): UINT;
  external 'GetTempFileNameW@kernel32.dll stdcall';

function GetVolumeNameForVolumeMountPointW(Root, Name: String; Size: LongWord): Integer;
  external 'GetVolumeNameForVolumeMountPointW@kernel32.dll stdcall';

function NormalizeDir(Dir: String): String;
begin
  Result := Trim(Dir);
  if Result <> '' then
    Result := RemoveBackslashUnlessRoot(Result);
end;

function VolumeIdOf(Dir: String): String;
var
  Root, Name: String;
begin
  Result := '';
  Root := ExtractFileDrive(Dir);
  if (Length(Root) < 2) or (Root[2] <> ':') then
    exit;
  SetLength(Name, 64);
  if GetVolumeNameForVolumeMountPointW(Root + '\', Name, 64) <> 0 then
    Result := Copy(Name, 1, Pos(#0, Name) - 1);
end;

// A drive letter can be reused while Iris is closed. Resolve a saved folder on
// its recorded volume, including when that drive came back under another letter.
function MountedFolderFor(Dir, Id: String): String;
var
  Root, Name: String;
  Mask: LongWord;
  I: Integer;
begin
  Result := NormalizeDir(Dir);
  if (Result = '') or (Id = '') then
    exit;
  Result := '';
  Mask := GetLogicalDrives();
  for I := 0 to 25 do
    if (Mask and (1 shl I)) <> 0 then
    begin
      Root := Chr(65 + I) + ':\';
      SetLength(Name, 64);
      if (GetVolumeNameForVolumeMountPointW(Root, Name, 64) <> 0) and
         (CompareText(Copy(Name, 1, Pos(#0, Name) - 1), Id) = 0) then
      begin
        Result := NormalizeDir(Root + Copy(Dir, 4, Length(Dir)));
        exit;
      end;
    end;
end;

function MountedModelFolder(Dir: String): String;
var
  Id: String;
begin
  Result := Dir;
  if (Dir = '') or not RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'ModelVolume', Id)
     or (Trim(Id) = '') then
    exit;
  Result := MountedFolderFor(Dir, Trim(Id));
end;

function InitializeSetup(): Boolean;
var
  Existing, Mounted: String;
begin
  PrevInstallDir := '';
  PrevInstallRawDir := '';
  PrevInstallVolume := '';
  if RegQueryStringValue(HKEY_CURRENT_USER, UNINST_SUBKEY, 'InstallLocation', Existing) then
  begin
    PrevInstallRawDir := NormalizeDir(Existing);
    PrevInstallDir := PrevInstallRawDir;
    if RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallVolume', PrevInstallVolume) then
    begin
      PrevInstallVolume := Trim(PrevInstallVolume);
      if (PrevInstallVolume <> '') and
         ((not DirExists(PrevInstallDir)) or (CompareText(VolumeIdOf(PrevInstallDir), PrevInstallVolume) <> 0)) then
      begin
        Mounted := MountedFolderFor(PrevInstallRawDir, PrevInstallVolume);
        if Mounted <> '' then
          PrevInstallDir := Mounted;
      end;
    end;
  end;
  Result := True;
end;

procedure InitializeWizard();
begin
  if (PrevInstallDir <> '') and (PrevInstallRawDir <> '') and
     (CompareText(PrevInstallDir, PrevInstallRawDir) <> 0) and
     (CompareText(NormalizeDir(WizardForm.DirEdit.Text), PrevInstallRawDir) = 0) then
    WizardForm.DirEdit.Text := PrevInstallDir;
end;

// The uninstall entry disappears when Iris is removed. Keep the choice alongside
// the model preference so the next install can offer the same folder, following
// the drive even if it returned under another letter.
function DefaultIrisDir(Param: String): String;
var
  Saved, SavedVol, Mounted: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallFolder', Saved)
     or (Trim(Saved) = '') then
  begin
    Result := ExpandConstant('{localappdata}\Programs\Iris');
    exit;
  end;
  Saved := NormalizeDir(Saved);
  SavedVol := '';
  if RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallVolume', SavedVol) then
    SavedVol := Trim(SavedVol);
  if (SavedVol <> '') and
     ((not DirExists(Saved)) or (CompareText(VolumeIdOf(Saved), SavedVol) <> 0)) then
  begin
    Mounted := MountedFolderFor(Saved, SavedVol);
    if Mounted <> '' then
      Saved := Mounted;
  end;
  Result := Saved;
end;

function SameInstallVolumeIfKnown(Dir: String): Boolean;
var
  Actual: String;
begin
  Result := True;
  if PrevInstallVolume = '' then
    exit;
  Actual := VolumeIdOf(Dir);
  Result := (Actual <> '') and (CompareText(Actual, PrevInstallVolume) = 0);
end;

function HasIrisInstallMarker(Dir: String): Boolean;
var
  Base: String;
begin
  Base := AddBackslash(Dir);
  Result := FileExists(Base + 'iris-files.txt') or
            FileExists(Base + 'unins000.exe') or
            FileExists(Base + 'iris.exe') or
            FileExists(Base + 'iris-brain.exe');
end;

function IsIrisInstall(Dir: String): Boolean;
begin
  Result := (PrevInstallDir <> '') and (CompareText(Dir, PrevInstallDir) = 0) and
            HasIrisInstallMarker(Dir) and SameInstallVolumeIfKnown(Dir);
end;

// The uninstaller leaves unrelated files behind. Reuse the same folder instead
// of adding another \Iris on each reinstall, but never overwrite a name in use.
function CanReuseRememberedDir(Dir: String): Boolean;
var
  Saved, SavedVol, Mounted, ActualVol, Path: String;
  Files: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if (PrevInstallDir <> '') or
     not RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallFolder', Saved) then
    exit;
  Saved := NormalizeDir(Saved);
  SavedVol := '';
  if RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallVolume', SavedVol) then
    SavedVol := Trim(SavedVol);
  if SavedVol <> '' then
  begin
    ActualVol := VolumeIdOf(Dir);
    if (ActualVol = '') or (CompareText(ActualVol, SavedVol) <> 0) then
      exit;
    Mounted := MountedFolderFor(Saved, SavedVol);
    if Mounted <> '' then
      Saved := Mounted;
  end;
  if CompareText(Dir, Saved) <> 0 then
    exit;
  ExtractTemporaryFile('iris-files.txt');
  if not LoadStringsFromFile(ExpandConstant('{tmp}\iris-files.txt'), Files) then
    exit;
  for I := 0 to GetArrayLength(Files) - 1 do
  begin
    Path := AddBackslash(Dir) + Trim(Files[I]);
    if FileExists(Path) or DirExists(Path) then
      exit;
  end;
  Result := True;
end;

function DirIsNonEmpty(Dir: String): Boolean;
var
  Rec: TFindRec;
begin
  Result := False;
  if not DirExists(Dir) then
    exit;
  if FindFirst(AddBackslash(Dir) + '*', Rec) then
  try
    repeat
      if (Rec.Name <> '.') and (Rec.Name <> '..') then
      begin
        Result := True;
        break;
      end;
    until not FindNext(Rec);
  finally
    FindClose(Rec);
  end;
end;

function IsDriveRoot(Dir: String): Boolean;
begin
  Result := ((Length(Dir) = 2) and (Dir[2] = ':')) or
            ((Length(Dir) = 3) and (Dir[2] = ':') and (Dir[3] = '\'));
end;

function IsUnderFolder(Path, Ancestor: String): Boolean;
var
  P, A: String;
begin
  Result := False;
  A := NormalizeDir(Ancestor);
  if A = '' then
    exit;
  P := NormalizeDir(Path);
  if CompareText(P, A) = 0 then
    Result := True
  else if (Length(P) > Length(A)) and
          (CompareText(Copy(P, 1, Length(A)), A) = 0) and
          (P[Length(A) + 1] = '\') then
    Result := True;
end;

function IsCloudSyncedFolder(Dir: String): Boolean;
var
  Lower: String;
begin
  Result :=
    IsUnderFolder(Dir, GetEnv('OneDrive')) or
    IsUnderFolder(Dir, GetEnv('OneDriveConsumer')) or
    IsUnderFolder(Dir, GetEnv('OneDriveCommercial'));
  if Result then
    exit;
  Lower := Lowercase(AddBackslash(Dir));
  Result := (Pos('\onedrive\', Lower) > 0) or
            (Pos('\dropbox\', Lower) > 0) or
            (Pos('\iclouddrive\', Lower) > 0) or
            (Pos('\google drive\', Lower) > 0);
end;

function CanWriteToTarget(Dir: String): Boolean;
var
  ProbeDir, ProbeFile, Parent: String;
begin
  Result := False;
  ProbeDir := NormalizeDir(Dir);
  while (ProbeDir <> '') and (not DirExists(ProbeDir)) do
  begin
    Parent := NormalizeDir(ExtractFileDir(ProbeDir));
    if CompareText(Parent, ProbeDir) = 0 then
      break;
    ProbeDir := Parent;
  end;
  if (ProbeDir = '') or (not DirExists(ProbeDir)) then
    exit;
  SetLength(ProbeFile, 260);
  if GetTempFileNameW(ProbeDir, 'irs', 0, ProbeFile) <> 0 then
    Result := DeleteFile(Copy(ProbeFile, 1, Pos(#0, ProbeFile) - 1));
end;

// The folder page is the last one before installing: its button says so.
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectDir then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Dir, Root: String;
  DriveType: UINT;
begin
  Result := True;
  if CurPageID <> wpSelectDir then
    exit;

  Dir := NormalizeDir(WizardForm.DirEdit.Text);
  if Dir = '' then
  begin
    SuppressibleMsgBox('Choose a folder for Iris.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;

  // Where Iris already is: nothing to ask or check. A silent update comes through here too, and
  // a question then would wait for ever on a screen nobody sees. (If its drive is away, the checks
  // below say so.)
  if IsIrisInstall(Dir) then
    exit;

  // Picking a bare drive root (e.g. D:\) installs into D:\Iris instead of scattering files at root.
  if IsDriveRoot(Dir) then
  begin
    Dir := AddBackslash(Dir) + 'Iris';
    WizardForm.DirEdit.Text := Dir;
  end;

  Root := ExtractFileDrive(Dir);
  if (Length(Root) < 2) or (Root[2] <> ':') then
  begin
    SuppressibleMsgBox('Iris can''t be installed on a network path. Choose a folder on a drive in this PC.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;

  DriveType := GetDriveTypeW(Root + '\');
  if DriveType = DRIVE_REMOTE then
  begin
    SuppressibleMsgBox('Iris can''t be installed on a network drive. Choose a folder on a drive in this PC.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;
  if DriveType = DRIVE_CDROM then
  begin
    SuppressibleMsgBox('Iris can''t be installed on a read-only disc. Choose another drive.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;
  if (DriveType = DRIVE_UNKNOWN) or (DriveType = DRIVE_NO_ROOT_DIR) then
  begin
    SuppressibleMsgBox('That drive isn''t available. Choose another folder.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;
  if DriveType = DRIVE_REMOVABLE then
  begin
    if SuppressibleMsgBox('That''s a removable drive. If you unplug it, Iris won''t be able to start.' + #13#10#13#10 +
        'Install Iris there anyway?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) <> IDYES then
    begin
      Result := False;
      exit;
    end;
  end;

  if IsCloudSyncedFolder(Dir) then
  begin
    SuppressibleMsgBox('Iris can''t be installed inside a cloud-synced folder. Choose a regular folder on this PC.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;

  // Non-empty folder that doesn't already hold Iris: tuck Iris into an \Iris subfolder so
  // nothing else in that folder is mixed with or removed alongside Iris.
  if DirIsNonEmpty(Dir) and not CanReuseRememberedDir(Dir) then
  begin
    Dir := AddBackslash(Dir) + 'Iris';
    WizardForm.DirEdit.Text := Dir;
    if DirIsNonEmpty(Dir) and not IsIrisInstall(Dir) and not CanReuseRememberedDir(Dir) then
    begin
      SuppressibleMsgBox('That folder already has other files in it. Choose an empty folder for Iris.', mbError, MB_OK, IDOK);
      Result := False;
      exit;
    end;
  end;

  if Length(Dir) > 180 then
  begin
    SuppressibleMsgBox('That folder path is too long for Iris. Choose a shorter folder path.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;

  if not CanWriteToTarget(Dir) then
  begin
    SuppressibleMsgBox('Iris can''t write to that folder. Choose another folder or drive.', mbError, MB_OK, IDOK);
    Result := False;
    exit;
  end;
end;

// Close the running copy before replacing its files, including in a remote session.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM iris.exe /T', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM iris-brain.exe /T', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

function IsSafeRelativeManifestPath(Entry: String): Boolean;
begin
  Result := (Entry <> '') and
            (Entry[1] <> '\') and
            (Entry[1] <> '/') and
            (Pos(':', Entry) = 0) and
            (Pos('..', Entry) = 0);
end;

procedure AddStr(var Arr: TArrayOfString; Value: String);
var
  N: Integer;
begin
  N := GetArrayLength(Arr);
  SetArrayLength(Arr, N + 1);
  Arr[N] := Value;
end;

// Capture the old manifest before the installer overwrites it. Older releases
// without a manifest have a fixed list of filenames.
function FilesBeforeInstall(OldDir: String): TArrayOfString;
var
  PreManifest: TArrayOfString;
  I: Integer;
begin
  SetArrayLength(Result, 0);
  if not IsIrisInstall(OldDir) then
    exit;
  if LoadStringsFromFile(AddBackslash(OldDir) + 'iris-files.txt', Result) then
    exit;
  SetArrayLength(PreManifest, 0);
  AddStr(PreManifest, 'iris.exe');
  AddStr(PreManifest, 'iris-brain.exe');
  AddStr(PreManifest, 'LICENSE-llama.cpp.txt');
  AddStr(PreManifest, 'LICENSE-LLVM-OpenMP.txt');
  AddStr(PreManifest, 'unins000.exe');
  AddStr(PreManifest, 'unins000.dat');
  AddStr(PreManifest, 'unins000.msg');
  AddStr(PreManifest, 'llama.dll');
  AddStr(PreManifest, 'ggml.dll');
  AddStr(PreManifest, 'ggml-base.dll');
  AddStr(PreManifest, 'libomp.dll');
  AddStr(PreManifest, 'ggml-vulkan.dll');
  AddStr(PreManifest, 'ggml-cpu.dll');
  AddStr(PreManifest, 'ggml-cpu-x64.dll');
  AddStr(PreManifest, 'ggml-cpu-sse42.dll');
  AddStr(PreManifest, 'ggml-cpu-sandybridge.dll');
  AddStr(PreManifest, 'ggml-cpu-ivybridge.dll');
  AddStr(PreManifest, 'ggml-cpu-piledriver.dll');
  AddStr(PreManifest, 'ggml-cpu-haswell.dll');
  AddStr(PreManifest, 'ggml-cpu-skylakex.dll');
  AddStr(PreManifest, 'ggml-cpu-cannonlake.dll');
  AddStr(PreManifest, 'ggml-cpu-cascadelake.dll');
  AddStr(PreManifest, 'ggml-cpu-icelake.dll');
  AddStr(PreManifest, 'ggml-cpu-cooperlake.dll');
  AddStr(PreManifest, 'ggml-cpu-zen4.dll');
  AddStr(PreManifest, 'ggml-cpu-alderlake.dll');
  AddStr(PreManifest, 'ggml-cpu-sapphirerapids.dll');
  AddStr(PreManifest, 'swiftCore.dll');
  AddStr(PreManifest, 'swiftCRT.dll');
  AddStr(PreManifest, 'swiftDispatch.dll');
  AddStr(PreManifest, 'swiftDistributed.dll');
  AddStr(PreManifest, 'swiftObservation.dll');
  AddStr(PreManifest, 'swiftRegexBuilder.dll');
  AddStr(PreManifest, 'swiftRemoteMirror.dll');
  AddStr(PreManifest, 'swiftSwiftOnoneSupport.dll');
  AddStr(PreManifest, 'swiftSynchronization.dll');
  AddStr(PreManifest, 'swiftWinSDK.dll');
  AddStr(PreManifest, 'swift_Builtin_float.dll');
  AddStr(PreManifest, 'swift_Concurrency.dll');
  AddStr(PreManifest, 'swift_Differentiation.dll');
  AddStr(PreManifest, 'swift_RegexParser.dll');
  AddStr(PreManifest, 'swift_StringProcessing.dll');
  AddStr(PreManifest, 'swift_Volatile.dll');
  AddStr(PreManifest, 'Foundation.dll');
  AddStr(PreManifest, 'FoundationEssentials.dll');
  AddStr(PreManifest, 'FoundationInternationalization.dll');
  AddStr(PreManifest, 'FoundationNetworking.dll');
  AddStr(PreManifest, 'FoundationXML.dll');
  AddStr(PreManifest, 'vcruntime140_threads.dll');
  AddStr(PreManifest, 'vcomp140.dll');
  AddStr(PreManifest, '_FoundationICU.dll');
  AddStr(PreManifest, 'BlocksRuntime.dll');
  AddStr(PreManifest, 'dispatch.dll');
  AddStr(PreManifest, 'concrt140.dll');
  AddStr(PreManifest, 'msvcp140.dll');
  AddStr(PreManifest, 'msvcp140_1.dll');
  AddStr(PreManifest, 'msvcp140_2.dll');
  AddStr(PreManifest, 'msvcp140_atomic_wait.dll');
  AddStr(PreManifest, 'msvcp140_codecvt_ids.dll');
  AddStr(PreManifest, 'vccorlib140.dll');
  AddStr(PreManifest, 'vcruntime140.dll');
  AddStr(PreManifest, 'vcruntime140_1.dll');
  if FileExists(AddBackslash(OldDir) + 'llama\llama-server.exe') then
  begin
    for I := 0 to GetArrayLength(PreManifest) - 1 do
      if CompareText(ExtractFileExt(PreManifest[I]), '.dll') = 0 then
        AddStr(PreManifest, 'llama\' + PreManifest[I]);
    AddStr(PreManifest, 'llama\llama-server.exe');
    AddStr(PreManifest, 'llama\LICENSE');
    AddStr(PreManifest, 'llama\LICENSE-LLVM-OpenMP');
  end;
  Result := PreManifest;
end;

function InManifest(Name: String; Files: TArrayOfString): Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 0 to GetArrayLength(Files) - 1 do
    if CompareText(Name, Trim(Files[I])) = 0 then
      exit;
  Result := False;
end;

// Delete obsolete files only after installation succeeds. A DLL or llama\ file
// that wasn't in the previous bundle belongs to someone else.
procedure CleanupPreviousInstallFolder(NewDir: String);
var
  Current: TArrayOfString;
  I: Integer;
  Entry: String;
  Moving: Boolean;
begin
  if GetArrayLength(PreviousFiles) = 0 then
    exit;
  Moving := CompareText(PrevInstallDir, NewDir) <> 0;
  if not LoadStringsFromFile(AddBackslash(NewDir) + 'iris-files.txt', Current) then
    exit;
  if Moving then
  begin
    AddStr(PreviousFiles, 'unins000.exe');
    AddStr(PreviousFiles, 'unins000.dat');
    AddStr(PreviousFiles, 'unins000.msg');
  end;
  for I := 0 to GetArrayLength(PreviousFiles) - 1 do
  begin
    Entry := Trim(PreviousFiles[I]);
    if IsSafeRelativeManifestPath(Entry) and
       (Moving or ((CompareText(Copy(Entry, 1, 8), 'unins000') <> 0) and not InManifest(Entry, Current))) then
      DeleteFile(AddBackslash(PrevInstallDir) + Entry);
  end;
  RemoveDir(AddBackslash(PrevInstallDir) + 'llama');
  if Moving then
    RemoveDir(PrevInstallDir);
end;

// If the user has Open at login enabled (Run\Iris exists), rewrite a stale path to the new
// install folder while leaving StartupApproved untouched (respecting Task Manager's toggle).
procedure RefreshLoginItemIfPresent();
var
  Existing, Desired: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, RUN_SUBKEY, 'Iris', Existing) then
    exit;
  if Trim(Existing) = '' then
    exit;
  Desired := '"' + ExpandConstant('{app}\iris.exe') + '"';
  if CompareText(Trim(Existing), Desired) <> 0 then
    RegWriteStringValue(HKEY_CURRENT_USER, RUN_SUBKEY, 'Iris', Desired);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  NewDir, NewVol: String;
begin
  if CurStep = ssInstall then
    PreviousFiles := FilesBeforeInstall(PrevInstallDir);
  if CurStep <> ssPostInstall then
    exit;
  NewDir := NormalizeDir(ExpandConstant('{app}'));
  RegWriteStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallFolder', NewDir);
  NewVol := VolumeIdOf(NewDir);
  if NewVol <> '' then
    RegWriteStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallVolume', NewVol)
  else
    RegDeleteValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'InstallVolume');
  CleanupPreviousInstallFolder(NewDir);
  RefreshLoginItemIfPresent();
end;

// Exact model filenames Iris owns on Windows (current + superseded pins). Never use a wide glob
// or recursive delete on a user-chosen model folder.
function KnownModelFileNames(): TArrayOfString;
begin
  SetArrayLength(Result, 9);
  Result[0] := 'iris-gemma-4-e4b-it-v0.8-Q4_K_M.gguf';
  Result[1] := 'iris-qwen-3.5-2b-v0.8-Q4_K_S.gguf';
  Result[2] := 'iris-qwen-3.5-0.8b-v0.8-Q4_K_S.gguf';
  Result[3] := 'iris-gemma-4-e2b-it-Q4_K_M.gguf';
  Result[4] := 'iris-gemma-4-e4b-it-Q4_K_M.gguf';
  Result[5] := 'iris-qwen-3.5-2b-Q4_K_S.gguf';
  Result[6] := 'iris-qwen-3.5-0.8b-Q4_K_S.gguf';
  // The add-ons Fix uses with Fast and Tiny (LlamaModel.addonFile).
  Result[7] := 'iris-qwen-3.5-2b-fix-v1-Q8_0.gguf';
  Result[8] := 'iris-qwen-3.5-0.8b-fix-v1-Q8_0.gguf';
end;

function FileSizeBytes(Path: String): Int64;
var
  Rec: TFindRec;
begin
  Result := 0;
  if FindFirst(Path, Rec) then
  try
    Result := Int64(Rec.SizeHigh) * 4294967296 + Rec.SizeLow;
  finally
    FindClose(Rec);
  end;
end;

function OwnedModelBytesInDir(Dir: String): Int64;
var
  Names: TArrayOfString;
  I: Integer;
  Base: String;
begin
  Result := 0;
  if (Dir = '') or (not DirExists(Dir)) then
    exit;
  Names := KnownModelFileNames();
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    Base := AddBackslash(Dir) + Names[I];
    Result := Result + FileSizeBytes(Base) + FileSizeBytes(Base + '.part');
  end;
end;

procedure DeleteOwnedModelFilesInDir(Dir: String);
var
  Names: TArrayOfString;
  I: Integer;
  Base: String;
begin
  if (Dir = '') or (not DirExists(Dir)) then
    exit;
  Names := KnownModelFileNames();
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    Base := AddBackslash(Dir) + Names[I];
    DeleteFile(Base);
    DeleteFile(Base + '.part');
    DeleteFile(Base + '.part.lock');
  end;
end;

// The usual folder can contain other files too. Only remove cache files in
// Iris's naming schemes. Never follow a junction into a different directory.
function PlainFolder(Dir: String): Boolean;
var
  Rec: TFindRec;
begin
  Result := False;
  if FindFirst(Dir, Rec) then
  begin
    Result := (Rec.Attributes and (ATTR_DIRECTORY or ATTR_REPARSE)) = ATTR_DIRECTORY;
    FindClose(Rec);
  end;
end;

procedure DeleteCacheFiles(Dir, Pattern: String);
var
  Rec: TFindRec;
begin
  if FindFirst(AddBackslash(Dir) + Pattern, Rec) then
  try
    repeat
      if (Rec.Attributes and (ATTR_DIRECTORY or ATTR_REPARSE)) = 0 then
        DeleteFile(AddBackslash(Dir) + Rec.Name);
    until not FindNext(Rec);
  finally
    FindClose(Rec);
  end;
end;

procedure DeleteModelSnapshots(Root, FolderPattern, FilePattern: String);
var
  Rec: TFindRec;
  Dir: String;
begin
  if not PlainFolder(Root) then
    exit;
  if FindFirst(AddBackslash(Root) + FolderPattern, Rec) then
  try
    repeat
      Dir := AddBackslash(Root) + Rec.Name;
      if PlainFolder(Dir) then
      begin
        DeleteCacheFiles(Dir, FilePattern);
        RemoveDir(Dir);
      end;
    until not FindNext(Rec);
  finally
    FindClose(Rec);
  end;
  RemoveDir(Root);
end;

procedure DeleteUsualModels(Dir: String);
begin
  if not PlainFolder(Dir) then
    exit;
  DeleteOwnedModelFilesInDir(Dir);
  DeleteFile(Dir + '\loading.breadcrumb');
  DeleteCacheFiles(Dir, 'warmup-????????-????????.txt');
  DeleteCacheFiles(Dir, 'gpu-disabled-????????.flag');
  DeleteCacheFiles(Dir, 'addon-????????-????????.strikes');
  DeleteCacheFiles(Dir, 'addon-????????.right');
  DeleteCacheFiles(Dir, 'graphics-card-????????-????????.txt');
  DeleteModelSnapshots(Dir + '\prefix', 'v1-*-????????-*-*-????????*', '*-????????.irs');
  DeleteModelSnapshots(Dir + '\slots', '*-*-q8kv-*', '*.bin');
  DeleteModelSnapshots(Dir + '\slots', '*-*-f16kv-*', '*.bin');
  RemoveDir(Dir);
end;

// Tenths of a GB as setup counts them (1,000,000,000 bytes: "2.8 GB"), not Explorer's GiB.
function BytesToTenthsOfGB(Bytes: Int64): Int64;
begin
  Result := (Bytes + 50000000) div 100000000;
end;

function FormatModelSize(Bytes: Int64): String;
var
  Tenths, MB: Int64;
begin
  Result := '';
  if Bytes <= 0 then
    exit;
  if Bytes >= 1000000000 then
  begin
    Tenths := BytesToTenthsOfGB(Bytes);
    Result := ' It takes ' + IntToStr(Tenths div 10) + '.' + IntToStr(Tenths mod 10) + ' GB.';
  end else
  begin
    MB := (Bytes + 500000) div 1000000;
    if MB < 1 then
      MB := 1;
    Result := ' It takes ' + IntToStr(MB) + ' MB.';
  end;
end;

// Uninstalling: the update download and its log always go; the model goes too unless the person
// says keep it (one prompt naming the drive and size). Yes is the default, and a silent uninstall
// removes it. On a chosen folder, only Iris's exact model filenames are removed and RemoveDir is
// non-recursive. Absent drives are skipped and the registry hint is kept on No. Settings
// (%APPDATA%\Iris) stay so reinstalling picks up where they were.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Iris, UsualModels, ChosenModels, Drive, Size, Prompt: String;
  ChosenBytes, UsualBytes, TotalBytes: Int64;
  HasChosenHint, ChosenDifferent: Boolean;
begin
  if CurUninstallStep <> usPostUninstall then
    exit;
  Iris := ExpandConstant('{localappdata}\Iris');
  UsualModels := Iris + '\models';
  DelTree(Iris + '\update', True, True, True);
  DelTree(Iris + '\vulkan-cache', True, True, True);
  DeleteFile(Iris + '\update.log');
  // What Iris did in the last 7 days (gpui/src/record.rs): with no Iris to clear it, it would stay for good.
  DeleteFile(Iris + '\record.log');
  DeleteFile(Iris + '\record.new');

  ChosenModels := '';
  HasChosenHint := RegQueryStringValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'ModelFolder', ChosenModels);
  ChosenModels := MountedModelFolder(NormalizeDir(ChosenModels));
  if ChosenModels = '' then
    HasChosenHint := False;
  ChosenDifferent := HasChosenHint and (CompareText(ChosenModels, NormalizeDir(UsualModels)) <> 0);

  ChosenBytes := 0;
  if ChosenDifferent and PlainFolder(ChosenModels) then
    ChosenBytes := OwnedModelBytesInDir(ChosenModels);

  UsualBytes := 0;
  if PlainFolder(UsualModels) then
    UsualBytes := OwnedModelBytesInDir(UsualModels);

  TotalBytes := ChosenBytes + UsualBytes;

  if ChosenDifferent and (ChosenBytes > 0) then
  begin
    Drive := ExtractFileDrive(ChosenModels);
    Size := FormatModelSize(TotalBytes);
    if Drive <> '' then
      Prompt := 'Delete the model Iris downloaded on drive ' + Drive + ' too?' + Size
    else
      Prompt := 'Delete the model Iris downloaded too?' + Size;
    Prompt := Prompt + #13#10#13#10 +
      'Keep it only if you''ll install Iris again and don''t want to download it twice.';
    if UninstallSilent or (MsgBox(Prompt, mbConfirmation, MB_YESNO or MB_DEFBUTTON1) = IDYES) then
    begin
      DeleteOwnedModelFilesInDir(ChosenModels);
      RemoveDir(ChosenModels);
      RegDeleteValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'ModelFolder');
      RegDeleteValue(HKEY_CURRENT_USER, IRIS_REG_SUBKEY, 'ModelVolume');
      DeleteUsualModels(UsualModels);
    end;
  end else if DirExists(UsualModels) then
  begin
    if UsualBytes > 0 then
    begin
      Size := FormatModelSize(UsualBytes);
      if UninstallSilent or (MsgBox('Delete the model Iris downloaded too?' + Size + #13#10#13#10 +
          'Keep it only if you''ll install Iris again and don''t want to download it twice.',
          mbConfirmation, MB_YESNO or MB_DEFBUTTON1) = IDYES) then
        DeleteUsualModels(UsualModels);
    end else
    begin
      // No model weights in the usual folder (e.g. models live on an unplugged chosen drive):
      // clean small local caches/slots without prompting and keep the ModelFolder hint.
      DeleteUsualModels(UsualModels);
    end;
  end;

  RemoveDir(Iris);
end;
