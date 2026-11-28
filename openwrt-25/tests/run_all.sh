#!/bin/sh
# 一键自检：语法 + 加密对拍 + 端到端
#
# 用法: ./tests/run_all.sh [/path/to/ucode]
#
# 覆盖:
#   1. 所有 .uc 文件的静态语法检查（ucode -c）
#   2. crypto.uc 与 srun_login.py 逐字节对拍（MD5/SHA1/HMAC/XXTEA/info/SSO）
#   3. mock 门户端到端：login → status → devices → logout
#   4. 非 curl 后端（uclient-fetch / wget）的登录路径

set -e

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
cd "$ROOT"

UCODE="${1:-}"
if [ -z "$UCODE" ]; then
	for c in ucode /tmp/ucode-src/build/ucode; do
		if command -v "$c" >/dev/null 2>&1 || [ -x "$c" ]; then UCODE="$c"; break; fi
	done
fi
[ -n "$UCODE" ] || { echo "找不到 ucode，请传入路径: ./tests/run_all.sh /path/to/ucode" >&2; exit 1; }
echo "ucode: $UCODE"

MODDIR="$(dirname "$UCODE")"
STUB=/tmp/jlau-uci-stub
mkdir -p "$STUB"
[ -f "$STUB/uci.uc" ] || cat > "$STUB/uci.uc" <<'EOF'
export function cursor() {
	return { get_all: function() { return {}; }, unload: function() {} };
}
EOF

echo
echo "== 1. 语法检查 =="
# 注意：ucode 的 -c 是单文件编译模式，不认 import/export（模块语义），
# 所以这里用「真的 import 一次」当编译探针。
for f in crypto http client; do
	if ! "$UCODE" -L "$MODDIR" -L "$STUB" -e "import * as m from '$ROOT/root/usr/libexec/jlau-srun/$f.uc';" 2>/tmp/jlau-syntax.err; then
		echo "  语法错误: $f.uc" >&2
		cat /tmp/jlau-syntax.err >&2
		exit 1
	fi
done
# CLI 入口与 rpcd 插件靠 --help/加载来探针
JLAU_SRUN_QUIET=1 JLAU_SRUN_HTTP_BACKEND=curl "$UCODE" -L "$MODDIR" -L "$STUB" \
	"$ROOT/root/usr/bin/jlau-srun" help >/dev/null 2>/tmp/jlau-syntax.err || {
	echo "  语法错误: root/usr/bin/jlau-srun" >&2; cat /tmp/jlau-syntax.err >&2; exit 1; }
echo "  ok（模块 + CLI 入口）"

echo
echo "== 2. 加密对拍 =="
python3 tools/verify_crypto.py "$UCODE"

echo
echo "== 3. 端到端（curl 后端）=="
JLAU_SRUN_HTTP_BACKEND=curl ./tests/mock_run.sh "$UCODE" 18101

echo
echo "== 4. 端到端（uclient-fetch 后端，用 shim 模拟）=="
SHIM=/tmp/jlau-shim
mkdir -p "$SHIM"
if true; then  # 每次重建，避免旧 shim 残留
	cat > "$SHIM/uclient-fetch" <<'EOF'
#!/bin/sh
# 假 uclient-fetch：尾部 URL 交给 curl，退出码透传。
# 真实 uclient-fetch 默认跟随 302（SSO 要靠这个），所以这里加 -L。
url=""
for a in "$@"; do url="$a"; done
exec /usr/bin/curl -sS -L -m 8 "$url"
EOF
	chmod +x "$SHIM/uclient-fetch"
fi
PATH="$SHIM:$PATH" JLAU_SRUN_HTTP_BACKEND=uclient-fetch ./tests/mock_run.sh "$UCODE" 18102 >/tmp/jlau-e2e2.log 2>&1 \
	&& echo "  ok（见 /tmp/jlau-e2e2.log）" \
	|| { echo "  失败，日志："; cat /tmp/jlau-e2e2.log; exit 1; }

echo
echo "全部通过 ✅"
