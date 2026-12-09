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

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
