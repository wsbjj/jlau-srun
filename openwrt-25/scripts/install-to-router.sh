#!/bin/sh
# 一键安装到 OpenWrt 25.12 路由器（apk）
#
# 用法: ./scripts/install-to-router.sh root@192.168.1.1 [版本号]

set -e

TARGET="${1:?用法: $0 root@192.168.1.1 [版本号]}"
VERSION="${2:-1.0.0}"
RELEASE="${PKG_RELEASE:-1}"

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
APK="$ROOT/dist/luci-app-jlau-srun_${VERSION}-r${RELEASE}_noarch.apk"

[ -f "$APK" ] || {
	echo "先打包: $ROOT/scripts/build-apk.sh $VERSION" >&2
	exit 1
}

echo "== 环境检查 =="
ssh "$TARGET" 'apk --version; ucode -e "print(\"ucode ok\\n\")"' || {
	echo "目标机上 apk / ucode 不可用 —— 这不是 OpenWrt 25.12+？" >&2
	exit 1
}

echo "== 安装依赖 =="
ssh "$TARGET" 'apk add ucode-mod-fs ucode-mod-math ucode-mod-uci ucode-mod-log luci-base 2>&1 | tail -3 || true'

echo "== 上传 =="
scp "$APK" "$TARGET:/tmp/"

echo "== 安装 =="
ssh "$TARGET" "apk add --allow-untrusted /tmp/$(basename "$APK")"

echo "== 启用 =="
ssh "$TARGET" '/etc/init.d/jlau-srun enable; /etc/init.d/jlau-srun restart; sleep 2; /usr/bin/jlau-srun probe || true'

cat <<EOF

下一步：
  1. LuCI「服务 → 校园网自动登录」填学号和密码
     或 ssh $TARGET 后编辑 /etc/config/jlau-srun
  2. /etc/init.d/jlau-srun restart
EOF
