; SofaDesk installer for Windows (Inno Setup 6.3 or newer).
; Built by packaging/windows/build-installer.ps1, which passes:
;   /DAppVersion=0.1.0      version shown in Windows Settings
;   /DOutputName=...        installer file name without .exe
;   /DSourceDir=...         folder holding the three .exe files
;   /DOutputDir=...         where the installer is written
;
; Updating: running a newer installer replaces the files in place (same AppId)
; and keeps pairings and settings, which live in %APPDATA%\sofadesk.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef OutputName
  #define OutputName "SofaDesk-Setup-" + AppVersion
#endif

[Setup]
; Never change AppId: Windows uses it to recognise an update.
AppId={{D128717D-5273-4759-B702-D745DF6B8384}
AppName=SofaDesk
AppVersion={#AppVersion}
AppVerName=SofaDesk {#AppVersion}
AppPublisher=SofaDesk
AppPublisherURL=https://github.com/oldgranola/sofadesk
DefaultDirName={autopf}\SofaDesk
DefaultGroupName=SofaDesk
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=SofaDesk
UninstallDisplayIcon={app}\sofadesk-desktop.exe
; Icon of the installer itself (the app icon is built into sofadesk-desktop.exe).
SetupIconFile=..\..\assets\icon\sofadesk.ico
; Close a running SofaDesk before replacing its files.
CloseApplications=force
RestartApplications=no
; The "start when I sign in" shortcut goes in the installing user's Startup folder.
UsedUserAreasWarning=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "Start SofaDesk when I sign in"; GroupDescription: "Other:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\sofadesk-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\sofadeskd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\sofadesk.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme

[Icons]
Name: "{autoprograms}\SofaDesk"; Filename: "{app}\sofadesk-desktop.exe"
Name: "{autodesktop}\SofaDesk"; Filename: "{app}\sofadesk-desktop.exe"; Tasks: desktopicon
Name: "{userstartup}\SofaDesk"; Filename: "{app}\sofadesk-desktop.exe"; Tasks: startup

[InstallDelete]
; If "start when I sign in" is unticked on an update, remove the old shortcut.
Type: files; Name: "{userstartup}\SofaDesk.lnk"; Tasks: not startup

[Run]
; Let the phone reach this PC (private networks only). Old rules are removed
; first so updates don't pile up duplicates.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SofaDesk"""; Flags: runhidden; StatusMsg: "Setting up the firewall..."
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""SofaDesk"" dir=in action=allow program=""{app}\sofadesk-desktop.exe"" profile=private enable=yes"; Flags: runhidden
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""SofaDesk"" dir=in action=allow program=""{app}\sofadeskd.exe"" profile=private enable=yes"; Flags: runhidden
Filename: "{app}\sofadesk-desktop.exe"; Description: "{cm:LaunchProgram,SofaDesk}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""SofaDesk"""; Flags: runhidden; RunOnceId: "RemoveFirewallRules"
