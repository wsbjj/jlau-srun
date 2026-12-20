#!/bin/sh
# 构建 luci-app-jlau-srun 的 .apk 包（OpenWrt 25.12 用 apk，不是 opkg）
#
# 用法:
#   ./scripts/build-apk.sh [版本号]
#
# 产物: dist/luci-app-jlau-srun_<版本>_noarch.apk
#
# 两种模式：
#   1. 有 apk-tools（Linux 原生 / OpenWrt SDK 的 staging_dir/host/bin/apk）
#      -> 直接 `apk mkpkg`，产物可 `apk add --allow-untrusted` 安装。
#   2. 只有 macOS 的 apk-tools（本地自己编的）
#      -> 同上，但需要 scripts/fakeroot_idmap.c 编出的 interpose 库，
#         否则包内属主会是构建机的普通用户。
#
# 环境变量:
#   APK_BIN   指定 apk 可执行文件（默认从 PATH 找，再退回 /tmp/apk-tools/build/src/apk）

set -e

PKG_NAME="luci-app-jlau-srun"
PKG_VERSION="${1:-1.0.0}"
PKG_RELEASE="${PKG_RELEASE:-1}"

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
BUILD="$ROOT/.build"
DIST="$ROOT/dist"
STAGE="$BUILD/stage"

die() { echo "错误: $*" >&2; exit 1; }

# ---------------------------------------------------------------- 找 apk
find_apk() {
	if [ -n "${APK_BIN:-}" ] && [ -x "$APK_BIN" ]; then
		echo "$APK_BIN"; return
	fi
	for c in apk /tmp/apk-tools/build/src/apk "$ROOT/../openwrt-sdk/staging_dir/host/bin/apk"; do
		if command -v "$c" >/dev/null 2>&1 || [ -x "$c" ]; then
			echo "$c"; return
		fi
	done
	echo ""
}

APK="$(find_apk)"
[ -n "$APK" ] || die "找不到 apk（apk-tools）。Linux 上装 apk-tools，或指定 APK_BIN=..."

echo "== 检查文件 =="
for f in \
	root/usr/bin/jlau-srun \
	root/usr/libexec/jlau-srun/crypto.uc \
	root/usr/libexec/jlau-srun/net.uc \
	root/usr/libexec/jlau-srun/http.uc \
	root/usr/libexec/jlau-srun/client.uc \
	root/etc/init.d/jlau-srun \
	root/etc/config/jlau-srun \
	root/usr/share/rpcd/ucode/jlau-srun.uc \
	root/usr/share/rpcd/acl.d/luci-app-jlau-srun.json \
	root/usr/share/luci/menu.d/luci-app-jlau-srun.json \
	htdocs/luci-static/resources/view/jlau-srun/main.js ; do
	[ -f "$ROOT/$f" ] || die "缺少文件: $f"
done
echo "  ok"

echo "== 准备打包目录 =="
rm -rf "$BUILD"
mkdir -p "$STAGE" "$DIST"

cp -a "$ROOT/root/." "$STAGE/"
mkdir -p "$STAGE/www"
cp -a "$ROOT/htdocs/." "$STAGE/www/"

chmod 0755 "$STAGE/usr/bin/jlau-srun" "$STAGE/etc/init.d/jlau-srun"
chmod 0644 "$STAGE/usr/libexec/jlau-srun/"*.uc
chmod 0600 "$STAGE/etc/config/jlau-srun"
find "$STAGE/www" -type f -exec chmod 0644 {} \;

# macOS 会给文件打 com.apple.provenance 之类扩展属性，apk 会把它们写进包
if command -v xattr >/dev/null 2>&1; then
	xattr -rc "$STAGE" 2>/dev/null || true
fi
find "$STAGE" -name '.DS_Store' -delete 2>/dev/null || true

echo "== 打包 =="
OUT="$DIST/${PKG_NAME}_${PKG_VERSION}-r${PKG_RELEASE}_noarch.apk"
rm -f "$OUT"

# macOS 专用：修 uid/gid 名称解析（Linux 上不需要，也没有 DYLD）
INTERPOSE=""
case "$(uname -s)" in
Darwin)
	SRC="$HERE/fakeroot_idmap.c"
	if [ -f "$SRC" ]; then
		cc -dynamiclib -O2 -o "$BUILD/fakeroot_idmap.dylib" "$SRC" 2>/dev/null \
			&& INTERPOSE="$BUILD/fakeroot_idmap.dylib"
	fi
	;;
esac

run_apk() {
	if [ -n "$INTERPOSE" ]; then
		DYLD_INSERT_LIBRARIES="$INTERPOSE" "$APK" mkpkg "$@"
	else
		"$APK" mkpkg "$@"
	fi
}

set -- \
	--info "name:$PKG_NAME" \
	--info "version:${PKG_VERSION}-r${PKG_RELEASE}" \
	--info "arch:noarch" \
	--info "description:吉林农业大学校园网（深澜 SRun）自动登录，含 LuCI 配置页" \
	--info "license:MIT" \
	--info "origin:$PKG_NAME" \
	--info "maintainer:jlau-srun contributors" \
	--info "depends:ucode ucode-mod-fs ucode-mod-math ucode-mod-uci ucode-mod-log luci-base curl"

# 安装/卸载脚本（apk 用 --script 传目录或单个文件）
SCRIPTS="$BUILD/scripts"
mkdir -p "$SCRIPTS"

cat > "$SCRIPTS/post-install" <<'EOF'
#!/bin/sh
[ -n "${IPKG_INSTROOT}" ] || {
	/etc/init.d/jlau-srun enable >/dev/null 2>&1
	/etc/init.d/jlau-srun restart >/dev/null 2>&1
	rm -f /tmp/luci-indexcache* 2>/dev/null
}
exit 0
EOF
chmod 0755 "$SCRIPTS/post-install"

# apk 的脚本参数格式是 "类型:路径"
set -- "$@" --script "post-install:$SCRIPTS/post-install" \
	--files "$STAGE" --output "$OUT" --no-xattrs

run_apk "$@" || die "apk mkpkg 失败"

echo "  产物: dist/$(basename "$OUT") ($(du -h "$OUT" | awk '{print $1}'))"

echo "== 包信息 =="
"$APK" adbdump "$OUT" 2>/dev/null | sed -n '1,30p' || true
