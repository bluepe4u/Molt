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

var
  ProgramVerified: Boolean;

function MoltFileBusy: Boolean;
var
  Path: String;
  Found: TFindRec;
  ReadOnly: Boolean;
  Probe: TFileStream;
begin
  Path := ExpandConstant('{app}\molt.exe');
  Result := False;
  if not FileExists(Path) then
    Exit;

  { A read-only file always fails the write probe. Leave the choice to
    remove the attribute or keep the file to Inno, then verify either way. }
  if FindFirst(Path, Found) then
  begin
    ReadOnly := (Found.Attributes and ReadOnlyAttribute) <> 0;
    FindClose(Found);
    if ReadOnly then
      Exit;
  end;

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
