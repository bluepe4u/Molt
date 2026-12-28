; Built in a private staging directory by package.py. No elevated setup or login.
[Setup]
AppId=bluepe4u.Molt
AppName=Molt
SetupIconFile=Molt.ico
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Molt
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=.
OutputBaseFilename=setup
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\molt.exe
CloseApplications=no
CreateUninstallRegKey=VerifyProgram
[Files]
Source: "payload\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Molt"; Filename: "{app}\molt.exe"; AppUserModelID: "bluepe4u.Molt"; IconFilename: "{app}\molt.exe"

[Code]
const
  Busy = 'Setup can''t replace Molt. If Molt is open, quit it, then try again.';
  Expected = '{#GetSHA256OfFile("payload\molt.exe")}';
  Failed = 'Molt was not installed. If Molt is open, quit it, then run Setup again.';
  ReadOnlyAttribute = 1;
  RemoveBusy = 'Uninstall can''t remove Molt. If Molt is open, quit it, then try again.';

var
  ProgramVerified: Boolean;

function IsReadOnly(const Path: String): Boolean;
var
  Found: TFindRec;
begin
  Result := False;
  if FindFirst(Path, Found) then
  begin
    Result := (Found.Attributes and ReadOnlyAttribute) <> 0;
    FindClose(Found);
  end;
end;

function MoltFileBusy: Boolean;
var
  Path: String;
  Probe: TFileStream;
begin
  Path := ExpandConstant('{app}\molt.exe');
  Result := False;
  if not FileExists(Path) then
    Exit;

  { A read-only file always fails the write probe. Leave the choice to
    remove the attribute or keep the file to Inno, then verify either way. }
  if IsReadOnly(Path) then
    Exit;

  { A running image and other programs can both block this open.
    Do not create, truncate or write the file. }
  try
    Probe := TFileStream.Create(Path, fmOpenWrite or fmShareDenyNone);
    Probe.Free;
  except
    Log(GetExceptionMessage);
    Result := True;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { ssInstall precedes all changes. Abort here exits Setup with a failure. }
  if CurStep = ssInstall then
    while MoltFileBusy do
    begin
      Log(Busy);
      if WizardSilent then
        Abort;
      if MsgBox(Busy, mbError, MB_RETRYCANCEL) <> IDRETRY then
        Abort;
    end;
end;

{ Inno lets a person skip a failed copy, even after the check above.
  Gate Installed apps on the actual bytes, before Inno writes the entry.
  Raising an exception in AfterInstall would still let Setup continue. }
function VerifyProgram: Boolean;
begin
  try
    ProgramVerified :=
      CompareText(GetSHA256OfFile(ExpandConstant('{app}\molt.exe')), Expected) = 0;
  except
    Log(GetExceptionMessage);
    ProgramVerified := False;
  end;
  Result := ProgramVerified;
  if not Result then
  begin
    Log(Failed);
    if not WizardSilent then
      MsgBox(Failed, mbError, MB_OK);
  end;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpFinished) and not ProgramVerified;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if not ProgramVerified then
    Result := 4;
end;

function RemoveFile(Path: String): BOOL;
  external 'DeleteFileW@kernel32.dll stdcall uninstallonly';
function OpenFileForRemoval(Path: String; Access, Sharing: DWORD; Security: UINT_PTR;
  Creation, Flags: DWORD; Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall uninstallonly';
function SetDisposition(FileHandle: THandle; InfoClass: DWORD; var Flags: DWORD; Size: DWORD): BOOL;
  external 'SetFileInformationByHandle@kernel32.dll stdcall uninstallonly';
function CloseFileHandle(FileHandle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall uninstallonly';

function RemoveProgram: Boolean;
const
  DeleteAccess = $10000;
  ShareAll = 7;
  OpenExisting = 3;
  OpenReparsePoint = $200000;
  FileDispositionInfoEx = 21;
  DispositionDelete = 1;
  PosixSemantics = 2;
  ForceImageCheck = 4;
  IgnoreReadOnly = $10;
var
  Path: String;
  ErrorCode: Integer;
  FileHandle: THandle;
  Flags: DWORD;
begin
  Path := ExpandConstant('{app}\molt.exe');
  Result := RemoveFile(Path);
  if Result then
    Exit;
  ErrorCode := DLLGetLastError;
  { Already removed: ERROR_FILE_NOT_FOUND or ERROR_PATH_NOT_FOUND. }
  Result := (ErrorCode = 2) or (ErrorCode = 3);
  if (ErrorCode <> 5) or not IsReadOnly(Path) then
    Exit;

  { Ignore read-only for this deletion only. Never clear the attribute on
    a blocked file, follow a link to its target or unlink a running image. }
  FileHandle := OpenFileForRemoval(Path, DeleteAccess, ShareAll, 0,
    OpenExisting, OpenReparsePoint, 0);
  if FileHandle = THandle(-1) then
    Exit;
  try
    Flags := DispositionDelete or PosixSemantics or ForceImageCheck or IgnoreReadOnly;
    Result := SetDisposition(FileHandle, FileDispositionInfoEx, Flags, SizeOf(Flags));
  finally
    CloseFileHandle(FileHandle);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  { After confirmation, before Inno touches anything. Setup's write probe
    cannot tell whether a handle shares delete access. Make removal itself
    the first operation so a new lock cannot slip in after a probe. }
  if CurUninstallStep = usUninstall then
    while not RemoveProgram do
    begin
      Log(RemoveBusy);
      if UninstallSilent then
        Abort;
      if MsgBox(RemoveBusy, mbError, MB_RETRYCANCEL) <> IDRETRY then
        Abort;
    end;
end;
