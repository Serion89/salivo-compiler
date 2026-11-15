; Salivo SDK installer for Windows (Inno Setup 6). Built by scripts/build_sdk.py:
;   ISCC /DVersion=<version> /DStage=<staged SDK folder> /DOutDir=<dist> sdk\windows\salivo.iss
; The installer unpacks the staged SDK to a temporary folder and runs its install.ps1, which installs
; the toolchain into %USERPROFILE%\.salivo for the current user (no administrator rights), adds it to
; the user PATH, installs the VS Code extension and the .sal file icon, and tests the installation.
; Uninstalling runs uninstall.ps1, which removes all of that again.

#ifndef Version
  #error Pass /DVersion=<version>
#endif

[Setup]
AppId={{7F4C2A1E-5B3D-4E8A-9C61-2D0F8B7A5E43}
AppName=Salivo
AppVersion={#Version}
AppVerName=Salivo {#Version}
AppPublisher=Salivo
AppPublisherURL=https://github.com/Serion89/Salivo
AppSupportURL=https://github.com/Serion89/Salivo/issues
DefaultDirName={localappdata}\Programs\Salivo
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=salivo-{#Version}-windows-x64-setup
SetupIconFile={#Stage}\assets\salivo.ico
UninstallDisplayIcon={app}\salivo.ico
UninstallDisplayName=Salivo {#Version}
LicenseFile={#Stage}\LICENSE
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern

[Files]
Source: "{#Stage}\*"; DestDir: "{tmp}\salivo-sdk"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#Stage}\uninstall.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\assets\salivo.ico"; DestDir: "{app}"; Flags: ignoreversion

[Run]
; A visible console: install.ps1 shows its progress and asks before installing LLVM or the C++ build tools
Filename: "powershell.exe"; Parameters: "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ""{tmp}\salivo-sdk\install.ps1"""; StatusMsg: "Installing the Salivo toolchain..."; Flags: waituntilterminated; Check: not WizardSilent
; Silent install (winget, /VERYSILENT): no prompts, no LLVM / C++ build tools download, hidden window
Filename: "powershell.exe"; Parameters: "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ""{tmp}\salivo-sdk\install.ps1"" -Unattended"; Flags: runhidden waituntilterminated; Check: WizardSilent

[UninstallRun]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\uninstall.ps1"""; Flags: runhidden waituntilterminated; RunOnceId: "SalivoUninstall"
