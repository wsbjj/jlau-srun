#!/bin/sh
# 端到端自测：起 mock 门户 → 跑 ucode 客户端的 login / status / logout / devices
#
# 用法: ./tests/mock_run.sh [/path/to/ucode] [port]

set -e

LUA="${1:-}"
[ -n "$LUA" ] || LUA="$(command -v ucode || echo /tmp/ucode-src/build/ucode)"
PORT="${2:-18080}"

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
cd "$ROOT"

[ -x "$LUA" ] || command -v "$LUA" >/dev/null 2>&1 || {
	echo "找不到 ucode: $LUA" >&2
	exit 1
}

# ucode 的模块搜索路径：本地构建目录里有 fs/math 等 .so
MODDIR="$(dirname "$(readlink -f "$LUA" 2>/dev/null || echo "$LUA")")"
LFLAGS="-L $MODDIR"

# uci 模块本地没有（OpenWrt 上有），给个桩，让 load_config 走文本分支
STUB=/tmp/jlau-uci-stub
mkdir -p "$STUB"
if [ ! -f "$STUB/uci.uc" ]; then
	cat > "$STUB/uci.uc" <<'EOF'
export function cursor() {
	return { get_all: function() { return {}; }, unload: function() {} };
}
EOF
fi
LFLAGS="$LFLAGS -L $STUB"

python3 tools/mock_portal.py --port "$PORT" > /tmp/jlau-mock.log 2>&1 &
MOCK_PID=$!
trap 'kill $MOCK_PID 2>/dev/null || true' EXIT INT TERM
sleep 1

export JLAU_SRUN_HTTP_BACKEND="${JLAU_SRUN_HTTP_BACKEND:-curl}"
export JLAU_SRUN_TEXT="config jlau-srun 'main'
	option username '20261794'
	option password 'jlau-test-pass'
	option portal 'http://127.0.0.1:$PORT'
	option ac_id '4'
	option sso 'http://127.0.0.1:$PORT'"

fail=0
step() { printf '\n== %s ==\n' "$1"; }
run() { $LUA $LFLAGS root/usr/bin/jlau-srun "$@" || fail=1; }

step "probe"
run probe

step "login"
run login --json

step "status"
run status

step "devices"
run devices

step "logout"
run logout

step "status（应离线）"
$LUA $LFLAGS root/usr/bin/jlau-srun status || true

printf '\n== 结果 ==\n'
if [ "$fail" -eq 0 ]; then
	echo "  全部通过"
else
	echo "  有失败项"
fi
exit "$fail"
