#!/bin/sh
# 打包 jlau-srun OpenWrt ipk（纯 shell，不依赖 OpenWrt SDK）
#
# 用法: ./scripts/build-ipk.sh [版本号]
# 产物: dist/luci-app-jlau-srun_<版本>_all.ipk
#
# ipk 结构（opkg 认的格式）：
#   ar 归档 = debian-binary + control.tar.gz + data.tar.gz

set -e

PKG_NAME="luci-app-jlau-srun"
PKG_VERSION="${1:-1.0.0}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
BUILD="$ROOT/.build"
DIST="$ROOT/dist"

echo "== 校验文件 =="
for f in files/usr/bin/jlau-srun \
	files/etc/init.d/jlau-srun \
	files/etc/config/jlau-srun \
	files/usr/lib/lua/jlau-srun/core.lua \
	files/usr/lib/lua/jlau-srun/net.lua \
	files/usr/lib/lua/jlau-srun/http.lua \
	files/usr/lib/lua/jlau-srun/client.lua \
	files/usr/lib/lua/jlau-srun/config.lua \
	files/usr/lib/lua/jlau-srun/json.lua \
	files/usr/lib/lua/jlau-srun/log.lua \
	files/usr/lib/lua/luci/controller/jlau-srun.lua \
	files/usr/lib/lua/luci/model/cbi/jlau-srun/main.lua; do
	[ -f "$ROOT/$f" ] || { echo "缺少文件: $f" >&2; exit 1; }
done
echo "  ok"

echo "== 准备打包目录 =="
rm -rf "$BUILD"
mkdir -p "$BUILD/data" "$BUILD/control" "$DIST"
cp -a "$ROOT/files/." "$BUILD/data/"

chmod 0755 "$BUILD/data/usr/bin/jlau-srun" "$BUILD/data/etc/init.d/jlau-srun"
chmod 0600 "$BUILD/data/etc/config/jlau-srun"
find "$BUILD/data/usr/lib/lua" -type f -exec chmod 0644 {} \;

SIZE="$(du -sk "$BUILD/data" | awk '{print $1}')"
cat > "$BUILD/control/control" <<EOF
Package: $PKG_NAME
Version: $PKG_VERSION
Depends: libc, lua, luci-base, curl
Source: feeds/luci/applications/$PKG_NAME
SourceName: $PKG_NAME
License: MIT
Section: luci
Architecture: all
Installed-Size: $SIZE
Description: 吉林农业大学校园网（深澜 SRun）自动登录客户端，含 LuCI 配置页。
EOF

cat > "$BUILD/control/conffiles" <<EOF
/etc/config/jlau-srun
EOF

cat > "$BUILD/control/postinst" <<'EOF'
#!/bin/sh
[ -n "${IPKG_INSTROOT}" ] || {
	/etc/init.d/jlau-srun enable >/dev/null 2>&1
	/etc/init.d/jlau-srun restart >/dev/null 2>&1
}
exit 0
EOF
chmod 0755 "$BUILD/control/postinst"

echo "== 打包 =="
( cd "$BUILD/control" && tar -czf ../control.tar.gz ./control ./conffiles ./postinst )
( cd "$BUILD/data" && tar -czf ../data.tar.gz . )
printf '2.0\n' > "$BUILD/debian-binary"

OUT="$DIST/${PKG_NAME}_${PKG_VERSION}_all.ipk"
rm -f "$OUT"
( cd "$BUILD" && ar -rc "$OUT" debian-binary control.tar.gz data.tar.gz )

echo "  产物: dist/$(basename "$OUT") ($(du -h "$OUT" | awk '{print $1}'))"
echo "== 内容 =="
ar -t "$OUT"
tar -tzf "$BUILD/data.tar.gz" | sed 's#^\./#  #' | head -20
