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
[Files]
Source: "payload\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
[Icons]
Name: "{userprograms}\Molt"; Filename: "{app}\molt.exe"; AppUserModelID: "bluepe4u.Molt"; IconFilename: "{app}\molt.exe"

[Code]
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
