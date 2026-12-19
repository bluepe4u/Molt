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
Name: "{userprograms}\Molt"; Filename: "{app}\molt.exe"; Parameters: "--choose-project"; AppUserModelID: "bluepe4u.Molt"; IconFilename: "{app}\molt.exe"
