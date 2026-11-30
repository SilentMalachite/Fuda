#!/usr/bin/env bash
# Phase 0-9 確認用: spike/fuda-spike を最小の macOS .app バンドルとして組み立てて起動する
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
APP_DIR="${REPO_ROOT}/target/debug/fuda-spike.app"
BIN_SRC="${REPO_ROOT}/target/debug/fuda-spike"
FONTS_SRC="${SCRIPT_DIR}/fonts"

cd "${REPO_ROOT}"
cargo build -p fuda-spike

rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources/fonts"

cp "${BIN_SRC}" "${APP_DIR}/Contents/MacOS/fuda-spike"
cp "${FONTS_SRC}/BIZUDPGothic-Regular.ttf" "${APP_DIR}/Contents/Resources/fonts/"
cp "${FONTS_SRC}/BIZUDPGothic-Bold.ttf" "${APP_DIR}/Contents/Resources/fonts/"
cp "${FONTS_SRC}/OFL.txt" "${APP_DIR}/Contents/Resources/fonts/"

cat <<'PLIST' > "${APP_DIR}/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>ja</string>
  <key>CFBundleDisplayName</key>
  <string>fuda-spike</string>
  <key>CFBundleExecutable</key>
  <string>fuda-spike</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.silentmalachite.fuda-spike</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>fuda-spike</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
PLIST

# アドホック署名を付与し、LaunchServices 経由で起動する
codesign --force --deep --sign - "${APP_DIR}"
echo "作成完了: ${APP_DIR}"
echo "起動します（先に別の fuda-spike が動いている場合はトレイから終了してください）"
open "${APP_DIR}"
