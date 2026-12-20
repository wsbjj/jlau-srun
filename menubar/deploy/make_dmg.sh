#!/bin/bash
# 打包成 DMG（拖拽安装）
# 用法: bash deploy/make_dmg.sh
set -euo pipefail

DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DIR"

APP_NAME="JLAU校园网"
if [ -n "${APP_VERSION:-}" ]; then
    VERSION="$APP_VERSION"
else
    VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$DIR/Cargo.toml" | head -n 1)"
fi
if [ -z "$VERSION" ]; then
    echo "无法确定版本号" >&2
    exit 1
fi
APP="$DIR/dist/$APP_NAME.app"
DMG="$DIR/dist/${APP_NAME}-${VERSION}.dmg"
STAGE="$DIR/dist/.dmg-stage"

echo "==> 重新打包 .app"
bash "$DIR/deploy/make_app.sh" >/dev/null

if [ -n "${MACOS_NOTARY_PROFILE:-}" ]; then
    if [ -z "${MACOS_SIGN_IDENTITY:-}" ] || [ "${MACOS_SIGN_IDENTITY}" = "-" ]; then
        echo "配置了 MACOS_NOTARY_PROFILE 但没有 MACOS_SIGN_IDENTITY（Developer ID）" >&2
        exit 1
    fi
    echo "==> 公证 .app"
    ZIP="$DIR/dist/.notarize.zip"
    rm -f "$ZIP"
    /usr/bin/ditto -c -k --keepParent "$APP" "$ZIP"
    xcrun notarytool submit "$ZIP" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
    xcrun stapler staple "$APP"
    rm -f "$ZIP"
fi

echo "==> 准备 DMG 内容"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"

# 卷图标（失败无碍）
if [ -f "$DIR/dist/AppIcon.icns" ] && command -v SetFile >/dev/null 2>&1; then
    cp "$DIR/dist/AppIcon.icns" "$STAGE/.VolumeIcon.icns"
    SetFile -a C "$STAGE" 2>/dev/null || true
fi

echo "==> 生成 DMG"
rm -f "$DMG"
hdiutil create \
    -volname "$APP_NAME" \
    -srcfolder "$STAGE" \
    -fs HFS+ \
    -format UDZO \
    -ov \
    "$DMG" >/dev/null

rm -rf "$STAGE"

if [ -n "${MACOS_SIGN_IDENTITY:-}" ] && [ "${MACOS_SIGN_IDENTITY}" != "-" ]; then
    echo "==> 签名 DMG"
    codesign --force --sign "$MACOS_SIGN_IDENTITY" --timestamp "$DMG"
fi

if [ -n "${MACOS_NOTARY_PROFILE:-}" ]; then
    echo "==> 公证 DMG 并装订票据"
    xcrun notarytool submit "$DMG" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG"
    spctl --assess --type open --context context:primary-signature -v "$DMG" || true
fi

echo
echo "==> 完成: $DMG"
echo "    大小: $(du -h "$DMG" | cut -f1)"
echo "    SHA256: $(shasum -a 256 "$DMG" | cut -d' ' -f1)"
echo
echo "首次打开（去掉隔离属性）:"
echo "    xattr -dr com.apple.quarantine '/Applications/$APP_NAME.app'"
echo "说明: 1.0.8 起应用内「检查更新」会自动下载替换并清隔离，不再需要手动退出或重新允许。"
