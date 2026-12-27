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
var
  ProgramVerified: Boolean;

function MoltInUse: Boolean;
var
  Path: String;
  Probe: TFileStream;
begin
  Path := ExpandConstant('{app}\molt.exe');
  Result := False;
  if not FileExists(Path) then
    Exit;

  { Windows refuses write access to a running image, including old versions.
    Open the existing file without creating, truncating or writing it. }
  try
    Probe := TFileStream.Create(Path, fmOpenWrite or fmShareDenyNone);
    Probe.Free;
  except
    Log(GetExceptionMessage);
    Result := True;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
const
  Busy = 'Molt is open. Quit Molt, then try again.';
begin
  { ssInstall precedes all changes. Abort here exits Setup with a failure. }
  if CurStep = ssInstall then
    while MoltInUse do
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
const
  Expected = '{#GetSHA256OfFile("payload\molt.exe")}';
  Failed = 'Molt was not installed. Quit Molt, then run Setup again.';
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
