; Inno Setup 6 script for WinOptiAI — Multilingual Dual-Mode Windows Installer Wizard
#ifndef MyAppVersion
  #define MyAppVersion "0.6.10"
#endif

#define MyAppName "WinOptiAI"
#define MyAppPublisher "TRODAI (Dairo · dairo707-maker) - WinOptiAI Open Source"
#define MyAppURL "https://github.com/dairo707-maker/WinOptiAI"
#define MyAppExeName "WinOptiAI.exe"
; v0.6.10: se instala la compilacion en carpeta (onedir), no el portable de un solo archivo.
#define SourceAppDir "..\dist\WinOptiAI"

[Setup]
AppId={{8F9D4A1C-3E2B-49A7-9C5D-7F120A98B31E}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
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
OutputDir=..\dist
OutputBaseFilename=WinOptiAI-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=yes

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pt_br"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"

[CustomMessages]
es.DesktopIcon=Crear un acceso directo en el Escritorio
en.DesktopIcon=Create a Desktop shortcut
pt_br.DesktopIcon=Criar um atalho na Area de Trabalho
pt.DesktopIcon=Criar um atalho no Ambiente de Trabalho

es.StartMenuIcon=Crear acceso directo en el Menu Inicio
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

es.SreGroup=Automatizacion SRE:
en.SreGroup=SRE Automation:
pt_br.SreGroup=Automacao SRE:
pt.SreGroup=Automacao SRE:

es.LaunchNow=Ejecutar {#MyAppName} ahora
en.LaunchNow=Launch {#MyAppName} now
pt_br.LaunchNow=Executar {#MyAppName} agora
pt.LaunchNow=Executar {#MyAppName} agora

; v0.6.11: aviso cuando WinOptiAI sigue abierto (el instalador ya no cierra procesos a la fuerza).
es.AppStillRunning=WinOptiAI sigue abierto, quiza como Administrador en la bandeja junto al reloj. Haga clic derecho en su icono y elija "Salir de WinOptiAI". Luego pulse Atras y Siguiente para continuar.
en.AppStillRunning=WinOptiAI is still running, perhaps as Administrator in the system tray. Right-click its icon and choose "Salir de WinOptiAI". Then click Back and Next to continue.
pt_br.AppStillRunning=O WinOptiAI ainda esta aberto, talvez como Administrador na bandeja do relogio. Clique com o botao direito no icone e escolha "Salir de WinOptiAI". Depois clique em Voltar e Avancar para continuar.
pt.AppStillRunning=O WinOptiAI ainda esta aberto, talvez como Administrador na area de notificacao. Clique com o botao direito no icone e escolha "Salir de WinOptiAI". Depois clique em Retroceder e Seguinte para continuar.
es.AppStillRunningUninstall=WinOptiAI sigue abierto. Cierrelo desde su icono junto al reloj (clic derecho, "Salir de WinOptiAI") y pulse Reintentar.
en.AppStillRunningUninstall=WinOptiAI is still running. Close it from its tray icon (right-click, "Salir de WinOptiAI") and click Retry.
pt_br.AppStillRunningUninstall=O WinOptiAI ainda esta aberto. Feche-o pelo icone na bandeja (botao direito, "Salir de WinOptiAI") e clique em Repetir.
pt.AppStillRunningUninstall=O WinOptiAI ainda esta aberto. Feche-o pelo icone na area de notificacao (botao direito, "Salir de WinOptiAI") e clique em Repetir.

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:ShortcutsGroup}"
Name: "startmenuicon"; Description: "{cm:StartMenuIcon}"; GroupDescription: "{cm:ShortcutsGroup}"
Name: "autostart"; Description: "{cm:AutoStartTask}"; GroupDescription: "{cm:SreGroup}"; Flags: unchecked

[Files]
Source: "{#SourceAppDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\INSTALL_GUIDE.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\BIOS_AND_THERMAL_GUIDE_LENOVO_82FE.md"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"
Name: "{group}\INSTALL_GUIDE"; Filename: "{app}\docs\INSTALL_GUIDE.md"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"; Tasks: desktopicon
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; AppUserModelID: "TRODAI.WinOptiAI"; Tasks: startmenuicon

[Registry]
; Sync installer language to HKCU so WinOptiAI launches in the same language
Root: HKCU; Subkey: "Software\WinOptiAI"; ValueType: string; ValueName: "Language"; ValueData: "{language}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: """{app}\{#MyAppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
; v0.6.1: refrescar la cache de iconos de Windows para que barra de tareas e Inicio muestren el icono nuevo.
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden skipifdoesntexist
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent
; v0.6.10: tras una actualizacion silenciosa desde la app, volver a abrir WinOptiAI (sin .cmd puente).
Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\docs"

[Code]
{ v0.6.11: sin taskkill ni consolas ocultas (incidente Bitdefender ATC, 30/11/2026).
  Antes el instalador mataba WinOptiAI.exe con "taskkill /F /T" y lo buscaba con
  "cmd /c tasklist | find" en ventanas ocultas: patron tipico de malware y ademas cerraba la app
  sin guardar. Ahora solo COMPRUEBA si la app sigue abierta mirando el mutex de instancia unica
  (core/single_instance.py: "Local\WinOptiAI-" + 12 primeros hex de SHA1("WinOptiAI|<usuario>")),
  espera a que se cierre sola (la actualizacion desde la app la cierra al abrir el instalador) y,
  si sigue abierta, pide a la persona que la cierre. Nunca termina procesos. }

const
  WaitSilentMs = 45000;   { actualizacion desde la app: la app se esta cerrando sola }
  WaitInteractiveMs = 3000;
  PollMs = 500;

function AppInstanceMutex(): String;
var
  UserName: String;
begin
  { Python: getpass.getuser() lee USERNAME en Windows; hashlib.sha1 sobre UTF-8. }
  UserName := GetEnv('USERNAME');
  if UserName = '' then
    UserName := GetUserNameString();
  Result := 'Local\WinOptiAI-' + Copy(GetSHA1OfString(Utf8Encode('WinOptiAI|' + UserName)), 1, 12);
end;

function AppIsRunning(): Boolean;
begin
  Result := CheckForMutexes(AppInstanceMutex());
end;

function WaitForAppToClose(TimeoutMs: Integer): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while AppIsRunning() and (Waited < TimeoutMs) do
  begin
    Sleep(PollMs);
    Waited := Waited + PollMs;
  end;
  Result := not AppIsRunning();
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  TimeoutMs: Integer;
begin
  Result := '';
  if WizardSilent() then
    TimeoutMs := WaitSilentMs
  else
    TimeoutMs := WaitInteractiveMs;
  if not WaitForAppToClose(TimeoutMs) then
    Result := CustomMessage('AppStillRunning');
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  while AppIsRunning() do
  begin
    if UninstallSilent() then
    begin
      Result := WaitForAppToClose(WaitSilentMs);
      Exit;
    end;
    if MsgBox(CustomMessage('AppStillRunningUninstall'), mbError, MB_RETRYCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
end;
