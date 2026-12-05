; Inno Setup 6 script for WinOptiAI (100% Rust + egui) — sin taskkill: al actualizar, la app se cierra
; sola y el instalador espera a que termine ([Code]); Restart Manager solo cierra la v0.6 en Python al migrar.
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
; Sin AppMutex: revisaba el mutex de la app al instante y pedia cerrarla aunque ya se estuviera
; cerrando para actualizar. La revision va en InitializeSetup e InitializeUninstall ([Code]).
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
; Solo en una instalacion nueva: despues lo maneja Configuracion de la app (Inicio y bandeja) y una
; actualizacion no debe volver a activarlo si la persona lo quito.
Name: "autostart"; Description: "{cm:AutoStartTask}"; GroupDescription: "{cm:SreGroup}"; Flags: unchecked; Check: IsFreshInstall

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

[Code]
// Mutex de instancia unica: el mismo nombre que SINGLE_INSTANCE_MUTEX en
// rust/crates/winopti-app/src/main.rs (lo comprueba release_packaging.rs).
const
  AppMutexName = 'Local\TRODAI_WinOptiAI_Rust_Instance';
  // Clave de desinstalacion de este AppId (existe si ya hay una version instalada).
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F9D4A1C-3E2B-49A7-9C5D-7F120A98B31E}_is1';
  // "Abrir con Windows": el mismo valor que escribe la app (winopti-apps/src/own_autostart.rs).
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  ApprovedKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';

// Instalacion nueva (no una actualizacion): solo entonces se ofrece abrir con Windows.
function IsFreshInstall(): Boolean;
var
  S: String;
begin
  Result := not (RegQueryStringValue(HKCU, UninstallKey, 'UninstallString', S) or
                 RegQueryStringValue(HKLM, UninstallKey, 'UninstallString', S));
end;

function AppIsRunning(): Boolean;
begin
  Result := CheckForMutexes(AppMutexName);
end;

// Espera hasta MaxMs milisegundos a que la app termine de cerrarse.
function WaitForAppExit(MaxMs: Integer): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while AppIsRunning() and (Waited < MaxMs) do
  begin
    Sleep(250);
    Waited := Waited + 250;
  end;
  Result := not AppIsRunning();
end;

// Si la app sigue abierta, pide cerrarla con el aviso de Inno ya traducido (el mismo que mostraba
// AppMutex) hasta que se cierre o la persona cancele.
function AskUntilClosed(const Msg: String): Boolean;
begin
  Result := not AppIsRunning();
  while not Result do
  begin
    if MsgBox(Msg, mbError, MB_OKCANCEL) <> IDOK then
      exit;
    Result := WaitForAppExit(3000);
  end;
end;

function InitializeSetup(): Boolean;
begin
  // Al actualizar desde Acerca de, la app abre este instalador en modo silencioso y enseguida se
  // cierra sola (deja sus tareas en un punto seguro, hasta unos 5 s). Se espera hasta 30 s antes
  // de preguntar: si se preguntaba al instante y la persona cancelaba, la app quedaba cerrada y
  // sin actualizar. Abierto a mano, con ventanas, pregunta de una vez.
  if WizardSilent() then
    WaitForAppExit(30000);
  Result := AskUntilClosed(FmtMessage(SetupMessage(msgSetupAppRunningError), ['{#MyAppName}']));
end;

function InitializeUninstall(): Boolean;
begin
  Result := AskUntilClosed(FmtMessage(SetupMessage(msgUninstallAppRunningError), ['{#MyAppName}']));
end;

// Al desinstalar quita "Abrir con Windows" si abre esta instalacion: lo pudo activar la ventana
// Configuracion de la app, y el registro de desinstalacion no lo conoce. Si abre otra copia (por
// ejemplo la portable), se respeta.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Cmd: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    if RegQueryStringValue(HKCU, RunKey, '{#MyAppName}', Cmd) and
       (Pos(Lowercase(ExpandConstant('{app}\{#MyAppExeName}')), Lowercase(Cmd)) > 0) then
    begin
      RegDeleteValue(HKCU, RunKey, '{#MyAppName}');
      RegDeleteValue(HKCU, ApprovedKey, '{#MyAppName}');
    end;
  end;
end;
