; Inno Setup 6 script for WinOptiAI (100% Rust + egui) — sin taskkill, cierre ordenado por Restart Manager.
; La version llega desde rust/scripts/build_rust_release.ps1 (/DMyAppVersion=, tomada de rust/Cargo.toml).
#ifndef MyAppVersion
  #define MyAppVersion "1.0.0"
#endif

#define MyAppName "WinOptiAI"
#define MyAppPublisher "TRODAI (Dairo · dairo707-maker) - WinOptiAI Open Source"
#define MyAppURL "https://github.com/dairo707-maker/WinOptiAI"
#define MyAppExeName "WinOptiAI.exe"
; El exe que se empaqueta: build_rust_release.ps1 pasa /DRustReleaseExe=dist_rust\app\WinOptiAI.exe
; (ya firmado cuando hay firma). Sin ese dato se usa la salida directa de cargo.
#ifndef RustReleaseExe
  #define RustReleaseExe "..\rust\target\release\winopti-app.exe"
#endif

[Setup]
AppId={{8F9D4A1C-3E2B-49A7-9C5D-7F120A98B31E}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
AppMutex=Local\TRODAI_WinOptiAI_Rust_Instance
CloseApplications=yes
RestartApplications=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#MyAppName}
DisableDirPage=no
AllowNoIcons=yes
DisableProgramGroupPage=no
DefaultGroupName={#MyAppName}
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icons\winoptiai.ico
WizardImageFile=..\assets\icons\wizard_large.bmp
WizardSmallImageFile=..\assets\icons\wizard_small.bmp
UninstallDisplayIcon={app}\{#MyAppExeName}
ChangesAssociations=yes
UninstallDisplayName={#MyAppName}
OutputDir=..\dist_rust
OutputBaseFilename=WinOptiAI-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=yes
; Ficha de version del instalador (editor, producto y version, igual que el exe). SignPath exige que
; nombre y version coincidan: la version de 4 partes es la misma que build.rs pone en el exe.
VersionInfoVersion={#MyAppVersion}.0
VersionInfoCompany=TRODAI
VersionInfoDescription={#MyAppName} - instalador
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}.0
VersionInfoProductTextVersion={#MyAppVersion}.0
VersionInfoTextVersion={#MyAppVersion}.0
VersionInfoCopyright=Copyright (c) TRODAI (Dairo). Licencia MIT.
; Firma con certificado local: build_rust_release.ps1 pasa /DSignToolName=winoptiai y /Swinoptiai=...
; cuando existen WINOPTIAI_SIGN_PFX o WINOPTIAI_SIGN_SHA1, y asi Inno firma el instalador y el
; desinstalador. Con SignPath (GitHub Actions) no se define: release.yml firma el instalador despues.
#ifdef SignToolName
SignTool={#SignToolName}
SignedUninstaller=yes
#endif

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pt_br"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"

[CustomMessages]
es.DesktopIcon=Crear un acceso directo en el Escritorio
en.DesktopIcon=Create a Desktop shortcut
pt_br.DesktopIcon=Criar um atalho na Área de Trabalho
pt.DesktopIcon=Criar um atalho no Ambiente de Trabalho

es.StartMenuIcon=Crear acceso directo en el Menú Inicio
en.StartMenuIcon=Create Start Menu shortcut
pt_br.StartMenuIcon=Criar atalho no Menu Iniciar
pt.StartMenuIcon=Criar atalho no Menu Iniciar

es.ShortcutsGroup=Accesos directos:
en.ShortcutsGroup=Shortcuts:
pt_br.ShortcutsGroup=Atalhos:
pt.ShortcutsGroup=Atalhos:

es.AutoStartTask=Iniciar WinOptiAI minimizado en la bandeja al arrancar Windows
en.AutoStartTask=Start WinOptiAI minimized to system tray on Windows startup
pt_br.AutoStartTask=Iniciar WinOptiAI minimizado na bandeja ao iniciar o Windows
pt.AutoStartTask=Iniciar WinOptiAI minimizado na bandeja ao arrancar o Windows

es.SreGroup=Automatización SRE:
en.SreGroup=SRE Automation:
pt_br.SreGroup=Automação SRE:
pt.SreGroup=Automação SRE:

es.WhatsNewShortcut=Novedades de WinOptiAI
en.WhatsNewShortcut=What's new in WinOptiAI
pt_br.WhatsNewShortcut=Novidades do WinOptiAI
pt.WhatsNewShortcut=Novidades do WinOptiAI

es.InstallGuideShortcut=Guía de instalación
en.InstallGuideShortcut=Installation guide (Spanish)
pt_br.InstallGuideShortcut=Guia de instalação (espanhol)
pt.InstallGuideShortcut=Guia de instalação (espanhol)

es.LaunchNow=Ejecutar {#MyAppName} ahora
en.LaunchNow=Launch {#MyAppName} now
pt_br.LaunchNow=Executar {#MyAppName} agora
pt.LaunchNow=Executar {#MyAppName} agora

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:ShortcutsGroup}"
Name: "startmenuicon"; Description: "{cm:StartMenuIcon}"; GroupDescription: "{cm:ShortcutsGroup}"
Name: "autostart"; Description: "{cm:AutoStartTask}"; GroupDescription: "{cm:SreGroup}"; Flags: unchecked

[InstallDelete]
Type: filesandordirs; Name: "{app}\_internal"
; Las notas y guias ya no van en Markdown (se abrian como texto plano): ahora son HTML con formato.
Type: files; Name: "{app}\README.md"
Type: files; Name: "{app}\CHANGELOG.md"
Type: files; Name: "{app}\docs\INSTALL_GUIDE.md"
Type: files; Name: "{app}\docs\BIOS_AND_THERMAL_GUIDE_LENOVO_82FE.md"
Type: files; Name: "{group}\INSTALL_GUIDE.lnk"
; Accesos que dejaron versiones anteriores (0.5.x y 0.6.x): la guia apuntaba al .md borrado arriba
; y habia dos de desinstalar. El de desinstalar se vuelve a crear con su nombre traducido.
Type: files; Name: "{group}\Guia de Instalacion.lnk"
Type: files; Name: "{group}\Uninstall {#MyAppName}.lnk"
Type: files; Name: "{group}\Desinstalar {#MyAppName}.lnk"
Type: files; Name: "{group}\Desinstalar o {#MyAppName}.lnk"

[Files]
Source: "{#RustReleaseExe}"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; HTML generado por rust/scripts/build_rust_release.ps1 (ejemplo export_notes de winopti-core).
Source: "..\dist_rust\docs\Novedades.html"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\dist_rust\docs\Guia-de-instalacion.html"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\dist_rust\docs\Guia-termica-BIOS-Lenovo-82FE.html"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"
Name: "{group}\{cm:WhatsNewShortcut}"; Filename: "{app}\docs\Novedades.html"
Name: "{group}\{cm:InstallGuideShortcut}"; Filename: "{app}\docs\Guia-de-instalacion.html"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"; Tasks: desktopicon
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"; Tasks: startmenuicon

[Registry]
Root: HKCU; Subkey: "Software\WinOptiAI"; ValueType: string; ValueName: "Language"; ValueData: "{language}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: """{app}\{#MyAppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden skipifdoesntexist
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\docs"
