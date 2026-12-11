#!/usr/bin/env bash
# Windows 安装包一条龙：编译 release → VMProtect 加壳（隐藏写死的 appsecret、防调试/防篡改）→ Inno Setup 打包。
# 用法：bash installer/package.sh [输出目录]        （不给输出目录就放桌面）
# 可用环境变量覆盖工具路径：VMPROTECT_CON、ISCC。
# 若存在 installer/review-monitor.vmp（GUI 里建的工程），加壳时用它，否则用 VMProtect 默认的整文件保护。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VMPROTECT="${VMPROTECT_CON:-/d/VMProtect Ultimate/VMProtect_Con.exe}"
ISCC="${ISCC:-$LOCALAPPDATA/Programs/Inno Setup 6/ISCC.exe}"
OUT="${1:-$(powershell -NoProfile -Command "[Environment]::GetFolderPath('Desktop')" | tr -d '\r')}"

RAW="target/release/review-monitor.exe"
PROTECTED="target/release/review-monitor.protected.exe"
PROJECT="installer/review-monitor.vmp"

echo "==> 1/4 编译 release"
cargo build --release --bin review-monitor

echo "==> 2/4 VMProtect 加壳"
rm -f "$PROTECTED"
if [ -f "$PROJECT" ]; then
  MSYS2_ARG_CONV_EXCL='*' MSYS_NO_PATHCONV=1 "$VMPROTECT" "$RAW" "$PROTECTED" -pf "$PROJECT"
else
  MSYS2_ARG_CONV_EXCL='*' MSYS_NO_PATHCONV=1 "$VMPROTECT" "$RAW" "$PROTECTED"
fi
[ -f "$PROTECTED" ] || { echo "加壳失败：没有生成 $PROTECTED" >&2; exit 1; }

echo "==> 3/4 准备 WebView2 引导安装器"
BOOT="installer/MicrosoftEdgeWebview2Setup.exe"
if [ ! -f "$BOOT" ]; then
  curl -L -sS --fail -o "$BOOT" "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
fi
[ -f "$BOOT" ] || { echo "WebView2 引导器下载失败：$BOOT" >&2; exit 1; }

echo "==> 4/4 Inno Setup 打包 → $OUT"
MSYS2_ARG_CONV_EXCL='*' MSYS_NO_PATHCONV=1 "$ISCC" /Q installer/review-monitor.iss "/DOutputDir=$OUT"

echo "完成，安装包在：$OUT"
