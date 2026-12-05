; The Inno Setup script for spud's Windows installer, which installs for the current user only, with
; no admin prompt. packaging/windows/package.ps1 compiles it with AppVersion (such as 0.1.0) and
; StageDir (the folder holding spud.exe and the licence files) defined. It keeps to syntax that
; Inno Setup 6.7 and 7 both accept, as the release workflow uses the copy on GitHub's runner image.
; It's saved as UTF-8 with a byte order mark, which Inno Setup needs to read the Ukrainian.

#ifndef AppVersion
  #error AppVersion must be defined, as /DAppVersion=0.1.0
#endif
#ifndef StageDir
  #error StageDir must be defined: the folder holding spud.exe and the licence files
#endif

[Setup]
; Windows knows the installed app by this ID, so an install of a newer version upgrades it in place.
; It must never change.
AppId={{D72B0E97-02EC-4F98-9BA0-D158F55B2F47}
AppName=spud
AppVersion={#AppVersion}
AppPublisher=Andrii Kohut
AppPublisherURL=https://github.com/andriykohut/spud
PrivilegesRequired=lowest
; With PrivilegesRequired=lowest, {autopf} is %LOCALAPPDATA%\Programs.
DefaultDirName={autopf}\spud
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=spud-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\crates\app\icons\app-icon.ico
UninstallDisplayIcon={app}\spud.exe
WizardStyle=modern
; The installer speaks the language of Windows' own UI, English when it's neither of these.
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[CustomMessages]
en.LaunchSpud=Launch spud
uk.LaunchSpud=Запустити spud

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion

; Both start spud in the user's own folder, which it opens when it remembers nothing. Without
; WorkingDir it would start in its install folder, and with "Reopen where I left off" on, keep
; going back there.
[Icons]
Name: "{autoprograms}\spud"; Filename: "{app}\spud.exe"; WorkingDir: "{%USERPROFILE}"

[Run]
Filename: "{app}\spud.exe"; Description: "{cm:LaunchSpud}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent
