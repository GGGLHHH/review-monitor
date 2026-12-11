; 差评监控 Windows 安装包（Inno Setup 6）。
; 用法：先 cargo build --release --bin review-monitor，再
;   ISCC.exe installer\review-monitor.iss /DOutputDir=<输出目录>
; 按用户安装到 %LOCALAPPDATA%\Programs，不要管理员权限；数据在 %APPDATA%\review-monitor，卸载不删。

#define AppName "差评监控"
#define AppVersion "0.1.2"
#define AppExe "review-monitor.exe"
; 要打进安装包的可执行文件：默认用 VMProtect 加壳后的；加壳前可临时指到未加壳的
#ifndef AppExeSource
  #define AppExeSource "..\target\release\review-monitor.protected.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{6B0E8B3C-2D7A-4F0E-9B61-5C2E7F1A9D43}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-安装-{#AppVersion}
SetupIconFile=..\crates\app\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; 程序开着（托盘里）时安装：先关掉它再覆盖
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "chs"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#AppExeSource}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
; WebView2 引导安装器：只有检测到运行时缺失才解压进来
Source: "MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: WebView2Missing

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
; 缺 WebView2 运行时就静默安装（/silent /install 无任何界面），装完再启动程序
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/silent /install"; StatusMsg: "正在安装 Microsoft Edge WebView2 运行时……"; Check: WebView2Missing; Flags: waituntilterminated runhidden
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[Code]
// 检测 Evergreen WebView2 运行时是否已安装（client id 固定）。
// 机器级装在 HKLM\...\WOW6432Node\...\EdgeUpdate，用户级装在 HKCU\...\EdgeUpdate。
const
  WV2_GUID = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function Installed(RootKey: Integer; SubKey: String): Boolean;
var
  pv: String;
begin
  Result := False;
  if RegQueryStringValue(RootKey, SubKey, 'pv', pv) then
    Result := (pv <> '') and (pv <> '0.0.0.0');
end;

function WebView2Missing(): Boolean;
begin
  Result := not (
    Installed(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\' + WV2_GUID) or
    Installed(HKLM, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\' + WV2_GUID) or
    Installed(HKCU, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\' + WV2_GUID)
  );
end;
