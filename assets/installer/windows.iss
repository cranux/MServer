; The Windows installer, built by scripts/package-windows.ps1 with Inno Setup 6.5 or newer.
; It needs no administrator rights: everything goes into one folder of the user's choice, and
; MServer keeps its data beside itself there.
#define Root SourcePath + "..\.."

[Setup]
AppId={{6F1B7C52-3C0B-4E0C-9A55-8E0D6B1F7A21}
AppName=MServer
AppVersion={#Version}
AppVerName=MServer {#Version}
AppPublisher=cranux
AppPublisherURL=https://github.com/cranux/MServer
VersionInfoVersion={#NumericVersion}
; The name src/single.rs gives a running MServer.
AppMutex=MServer-window
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Not "Program Files": Nginx, PHP and MySQL cannot cope with a space in their path.
DefaultDirName={sd}\MServer
DisableProgramGroupPage=yes
ShowLanguageDialog=auto
LicenseFile={#Root}\LICENSE.md
SetupIconFile={#Root}\assets\icon.ico
UninstallDisplayIcon={app}\MServer.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Root}\dist
OutputBaseFilename=MServer-{#Version}-windows-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh"; MessagesFile: "ChineseSimplified.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Messages]
en.SetupAppRunningError=MServer is running.%n%nRight-click its icon near the clock and choose Exit, then click OK. Nginx, MySQL and the other servers keep running.
zh.SetupAppRunningError=MServer 正在运行。%n%n请在任务栏右下角的 MServer 图标上点右键，选择“退出”，然后点“确定”继续。Nginx、MySQL 等服务不受影响。
fr.SetupAppRunningError=MServer est en cours d'exécution.%n%nFaites un clic droit sur son icône près de l'horloge, choisissez Quitter, puis cliquez sur OK. Nginx, MySQL et les autres serveurs restent actifs.
en.UninstallAppRunningError=MServer is running.%n%nRight-click its icon near the clock and choose Exit, then click OK.
zh.UninstallAppRunningError=MServer 正在运行。%n%n请在任务栏右下角的 MServer 图标上点右键，选择“退出”，然后点“确定”继续。
fr.UninstallAppRunningError=MServer est en cours d'exécution.%n%nFaites un clic droit sur son icône près de l'horloge, choisissez Quitter, puis cliquez sur OK.

[CustomMessages]
en.PlainFolder=Please choose a folder without spaces, accents or Chinese characters, such as D:\MServer. Nginx, PHP and MySQL do not work in other folders.
zh.PlainFolder=请选择不含空格和中文的目录，例如 D:\MServer。Nginx、PHP、MySQL 在其他目录里无法正常工作。
fr.PlainFolder=Choisissez un dossier sans espace ni caractère accentué, par exemple D:\MServer. Nginx, PHP et MySQL ne fonctionnent pas ailleurs.
en.ServiceRuns=The MServer Windows service is running. Stop it in MServer's settings, then start this again.
zh.ServiceRuns=MServer 的 Windows 服务正在运行。请先在 MServer 的“设置”里停止它，再重新运行安装程序。
fr.ServiceRuns=Le service Windows de MServer est actif. Arrêtez-le dans les réglages de MServer, puis relancez ce programme.
en.NotCleaned=MServer could not remove its Windows service or its PATH entry, so it was not uninstalled.
zh.NotCleaned=没能移除 MServer 的 Windows 服务或 PATH 设置，因此没有卸载。
fr.NotCleaned=MServer n'a pas pu retirer son service Windows ou son entrée PATH ; il n'a pas été désinstallé.
en.DataStays=Your websites, databases and settings were kept in%n%n%1%n%nDelete that folder yourself if you no longer need them.
zh.DataStays=你的网站、数据库和设置仍然保留在：%n%n%1%n%n如果不再需要，可以自己删除这个目录。
fr.DataStays=Vos sites, bases de données et réglages ont été conservés dans%n%n%1%n%nSupprimez ce dossier vous-même si vous n'en avez plus besoin.

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "{#Root}\target\release\mserver.exe"; DestDir: "{app}"; DestName: "MServer.exe"; Flags: ignoreversion
Source: "{#Root}\LICENSE.md"; DestDir: "{app}"; Flags: ignoreversion

[UninstallDelete]
; MServer puts it beside itself for terminals; see console/main.rs.
Type: files; Name: "{app}\MServer.com"

[Icons]
Name: "{autoprograms}\MServer"; Filename: "{app}\MServer.exe"
Name: "{autodesktop}\MServer"; Filename: "{app}\MServer.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\MServer.exe"; Description: "{cm:LaunchProgram,MServer}"; Flags: nowait postinstall skipifsilent

[Code]
{ MServer starts this with /UPDATE=1 to update itself, and ends right after. }
function InitializeSetup: Boolean;
var
  I: Integer;
begin
  if ExpandConstant('{param:UPDATE|0}') = '1' then
    for I := 1 to 150 do
      if CheckForMutexes('MServer-window') then
        Sleep(200);
  Result := True;
end;

{ It also names its data folder if it wants to be opened again. After a failed update that is still
  the old version. }
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if ExpandConstant('{param:DATA}') <> '' then
    Exec(ExpandConstant('{param:DIR}\MServer.exe'), ExpandConstant('--restarted --data "{param:DATA}"'), '', SW_SHOWNORMAL, ewNoWait, Code);
end;

function Plain(Dir: String): Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 1 to Length(Dir) do
    if (Ord(Dir[I]) <= 32) or (Ord(Dir[I]) > 126) then
      Result := False;
end;

function NextButtonClick(Page: Integer): Boolean;
begin
  Result := (Page <> wpSelectDir) or Plain(WizardDirValue);
  if not Result then
    SuppressibleMsgBox(CustomMessage('PlainFolder'), mbError, MB_OK, IDOK);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  { The folder may also come from the command line. }
  if not Plain(WizardDirValue) then
    Result := CustomMessage('PlainFolder')
  { The service keeps the program file open. }
  else if FileExists(ExpandConstant('{app}\MServer.exe'))
    and Exec(ExpandConstant('{cmd}'), '/c sc.exe query MServer | "%SystemRoot%\System32\find.exe" "RUNNING"', '', SW_HIDE, ewWaitUntilTerminated, Code)
    and (Code = 0) then
    Result := CustomMessage('ServiceRuns');
end;

function InitializeUninstall: Boolean;
var
  Code: Integer;
begin
  { Stops the servers and takes back what only works with this program. }
  Result := Exec(ExpandConstant('{app}\MServer.exe'), '--uninstall', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
  if not Result then
    SuppressibleMsgBox(CustomMessage('NotCleaned'), mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Data: String;
begin
  Data := ExpandConstant('{app}\data');
  if (Step = usPostUninstall) and DirExists(Data) then
    SuppressibleMsgBox(FmtMessage(CustomMessage('DataStays'), [Data]), mbInformation, MB_OK, IDOK);
end;
