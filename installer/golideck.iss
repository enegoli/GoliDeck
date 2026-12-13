; GoliDeck のインストーラー（Inno Setup 6）。
; installer\build-installer.ps1 から作ります。スクリプトが次の値を渡します:
;   AppVersion    Cargo.toml のバージョン
;   Stage         GoliDeck.exe などを集めたフォルダ
;   WithSkins     定義されていればスキンを同梱する
;   WithSettings  定義されていれば作成元 PC の設定（config.toml と icons）を同梱する
;   OutputSuffix  出力ファイル名の末尾（スキンや設定を同梱した個人用は "-personal"）

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Stage
  #error Stage is not defined: build with installer\build-installer.ps1
#endif
#ifndef OutputSuffix
  #define OutputSuffix ""
#endif

[Setup]
AppId={{66808AEC-452C-4EB2-92B3-CF2FC005B3D4}
AppName=GoliDeck
AppVersion={#AppVersion}
AppVerName=GoliDeck {#AppVersion}
AppPublisher=enegolin
VersionInfoVersion={#AppVersion}
VersionInfoDescription=GoliDeck Setup
; ユーザーごとのインストール（管理者権限は不要）: %LOCALAPPDATA%\Programs\GoliDeck
PrivilegesRequired=lowest
DefaultDirName={autopf}\GoliDeck
DefaultGroupName=GoliDeck
DisableProgramGroupPage=yes
ShowLanguageDialog=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\golideck.ico
UninstallDisplayIcon={app}\GoliDeck.exe
UninstallDisplayName=GoliDeck
WizardStyle=modern
WizardImageFile={#Stage}\wizard-164.bmp,{#Stage}\wizard-328.bmp
WizardSmallImageFile={#Stage}\wizard-small-55.bmp,{#Stage}\wizard-small-110.bmp
OutputBaseFilename=GoliDeck-Setup-{#AppVersion}{#OutputSuffix}
Compression=lzma2/max
SolidCompression=yes
; 実行中の GoliDeck は [Code] で閉じる（Restart Manager は常駐ウィンドウを閉じられない）
CloseApplications=no
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
en.GroupStartup=Startup:
en.TaskAutoStart=Start GoliDeck when Windows starts
en.GroupSettings=Settings:
en.TaskMySettings=Use settings (items and icons) from the source PC
en.ShortcutSettings=GoliDeck Settings
en.RunGoliDeck=Launch GoliDeck
en.StillRunning=GoliDeck is still open. Resolve any unsaved changes and close the dock and Settings before trying again.
en.AskDeleteSettings=Do you also want to delete your GoliDeck settings?%n%n%1%n%nYour items, imported icons, and skins will be removed. If you keep them, they will be reused when you reinstall GoliDeck.
ja.GroupStartup=起動:
ja.TaskAutoStart=Windows の起動時に GoliDeck を起動する
ja.GroupSettings=設定:
ja.TaskMySettings=作成元の PC の設定（アイテムとアイコン）を使う
ja.ShortcutSettings=GoliDeck の設定
ja.RunGoliDeck=GoliDeck を起動する
ja.StillRunning=GoliDeck がまだ開いています。未保存の設定を確認し、ドックと設定画面を閉じてからやり直してください。
ja.AskDeleteSettings=GoliDeck の設定も削除しますか？%n%n%1%n%nアイテムの並び、取り込んだアイコンとスキンが消えます。残しておけば、再インストールしたときにそのまま使えます。

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "{cm:TaskAutoStart}"; GroupDescription: "{cm:GroupStartup}"
#ifdef WithSettings
; この PC にまだ設定がない場合だけ選べる（既存の設定は上書きしない）
Name: "mysettings"; Description: "{cm:TaskMySettings}"; GroupDescription: "{cm:GroupSettings}"; Check: NoSettingsYet
#endif

[Files]
Source: "{#Stage}\GoliDeck.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
#ifdef WithSkins
; exe のフォルダの skins はスキンの検索先のひとつ
Source: "{#Stage}\skins\*"; DestDir: "{app}\skins"; Flags: ignoreversion recursesubdirs createallsubdirs
#endif
#ifdef WithSettings
Source: "{#Stage}\settings\*"; DestDir: "{userappdata}\GoliDeck"; Tasks: mysettings; Check: NoSettingsYet; \
  Flags: onlyifdoesntexist recursesubdirs createallsubdirs uninsneveruninstall
#endif

[InstallDelete]
; 旧バージョンがスタートメニュー直下に作成したショートカットを掃除する
Type: files; Name: "{autoprograms}\GoliDeck.lnk"
Type: files; Name: "{autoprograms}\GoliDeck の設定.lnk"
Type: files; Name: "{autoprograms}\GoliDeck Settings.lnk"

[Icons]
Name: "{group}\GoliDeck"; Filename: "{app}\GoliDeck.exe"
Name: "{group}\{cm:ShortcutSettings}"; Filename: "{app}\GoliDeck.exe"; Parameters: "--settings"
Name: "{autodesktop}\GoliDeck"; Filename: "{app}\GoliDeck.exe"; Tasks: desktopicon

[Registry]
; GoliDeck の設定画面の「Windows の起動時に起動する」と同じ値
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "GoliDeck"; \
  ValueData: """{app}\GoliDeck.exe"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\GoliDeck.exe"; Description: "{cm:RunGoliDeck}"; Flags: nowait postinstall skipifsilent
; サイレント更新で閉じたドックは起動し直す
Filename: "{app}\GoliDeck.exe"; Flags: nowait; Check: RestartAfterSilentUpdate

[Code]
const
  WM_CLOSE = $0010;
  DockClass = 'GoliDeck.Dock';
  SettingsTitleJa = 'GoliDeck 設定';
  SettingsTitleEn = 'GoliDeck Settings';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

var
  SettingsExisted: Boolean;
  DockWasRunning: Boolean;

function SettingsDir: String;
begin
  Result := ExpandConstant('{userappdata}\GoliDeck');
end;

function InitializeSetup: Boolean;
begin
  SettingsExisted := FileExists(SettingsDir + '\config.toml');
  Result := True;
end;

function NoSettingsYet: Boolean;
begin
  Result := not SettingsExisted;
end;

function RestartAfterSilentUpdate: Boolean;
begin
  Result := DockWasRunning and WizardSilent;
end;

{ 実行中のドックと設定画面に閉じるよう頼み、終わるまで待つ。ドックが動いていたら True。 }
function FindSettingsWindow: HWND;
begin
  Result := FindWindowByWindowName(SettingsTitleJa);
  if Result = 0 then
    Result := FindWindowByWindowName(SettingsTitleEn);
end;

function CloseGoliDeck: Boolean;
var
  Wnd: HWND;
  I: Integer;
begin
  Wnd := FindWindowByWindowName(SettingsTitleJa);
  if Wnd <> 0 then
    PostMessage(Wnd, WM_CLOSE, 0, 0);
  Wnd := FindWindowByWindowName(SettingsTitleEn);
  if Wnd <> 0 then
    PostMessage(Wnd, WM_CLOSE, 0, 0);
  Wnd := FindWindowByClassName(DockClass);
  Result := Wnd <> 0;
  if Result then
    PostMessage(Wnd, WM_CLOSE, 0, 0);
  for I := 1 to 50 do
  begin
    if (FindWindowByClassName(DockClass) = 0) and (FindSettingsWindow = 0) then
      Break;
    Sleep(100);
  end;
  { ウィンドウが消えてからプロセスが終わるまでの猶予 }
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if CloseGoliDeck then
    DockWasRunning := True;
  Result := '';
  { 保存の競合やエラーでは設定画面が WM_CLOSE を取り消すことがある。 }
  if (FindWindowByClassName(DockClass) <> 0) or (FindSettingsWindow <> 0) then
    Result := CustomMessage('StillRunning');
end;

function InitializeUninstall: Boolean;
begin
  CloseGoliDeck;
  Result := (FindWindowByClassName(DockClass) = 0) and (FindSettingsWindow = 0);
  if (not Result) and (not UninstallSilent) then
    MsgBox(CustomMessage('StillRunning'), mbError, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    { 自動起動は GoliDeck の設定画面からもオンにできる: この exe を指していれば消す }
    if RegQueryStringValue(HKCU, RunKey, 'GoliDeck', Value) and
       (CompareText(Value, '"' + ExpandConstant('{app}\GoliDeck.exe') + '"') = 0) then
      RegDeleteValue(HKCU, RunKey, 'GoliDeck');
  end;
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) and DirExists(SettingsDir) then
  begin
    if MsgBox(FmtMessage(CustomMessage('AskDeleteSettings'), [SettingsDir]),
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(SettingsDir, True, True, True);
  end;
end;
