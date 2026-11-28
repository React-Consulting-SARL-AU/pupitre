#define Version GetEnv("PUPITRE_RELEASE_VERSION")
#define UrlScheme GetEnv("PUPITRE_URL_SCHEME")
#define Binary GetEnv("PUPITRE_BINARY")
#define Output GetEnv("PUPITRE_PACKAGE_DIR")

[Setup]
AppId=Pupitre
AppName=Pupitre
AppVersion={#Version}
AppPublisher=React Consulting SARL AU
DefaultDirName={localappdata}\Programs\Pupitre
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
OutputDir={#Output}
OutputBaseFilename=Pupitre-{#Version}-x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
WizardStyle=modern

[Files]
Source: "{#Binary}"; DestDir: "{app}"; DestName: "Pupitre.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Pupitre"; Filename: "{app}\Pupitre.exe"

[Registry]
Root: HKCU; Subkey: "Software\Classes\{#UrlScheme}"; ValueType: string; ValueData: "URL:Pupitre"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#UrlScheme}"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\{#UrlScheme}\shell\open\command"; ValueType: string; ValueData: """{app}\Pupitre.exe"" ""%1"""

[Run]
Filename: "{app}\Pupitre.exe"; Flags: nowait postinstall skipifsilent
