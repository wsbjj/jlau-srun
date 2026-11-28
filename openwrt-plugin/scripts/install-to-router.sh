#!/bin/sh
# 一键安装到路由器（scp + opkg 本地安装）
#
# 用法: ./scripts/install-to-router.sh root@192.168.1.1 [版本号]

set -e

TARGET="${1:?用法: $0 root@192.168.1.1 [版本号]}"
VERSION="${2:-1.0.0}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
IPK="$ROOT/dist/luci-app-jlau-srun_${VERSION}_all.ipk"

[ -f "$IPK" ] || {
	echo "先打包: $ROOT/scripts/build-ipk.sh $VERSION" >&2
	exit 1
}

echo "== 上传 $IPK =="
scp "$IPK" "$TARGET:/tmp/"

echo "== 安装 =="
ssh "$TARGET" "opkg update >/dev/null 2>&1 || true; opkg install --force-reinstall /tmp/$(basename "$IPK")"

echo "== 启用并启动 =="
ssh "$TARGET" "/etc/init.d/jlau-srun enable; /etc/init.d/jlau-srun restart; sleep 2; /etc/init.d/jlau-srun status 2>/dev/null || true"

echo
echo "下一步：在 LuCI「服务 → 校园网自动登录」填学号和密码，或直接编辑 /etc/config/jlau-srun"
