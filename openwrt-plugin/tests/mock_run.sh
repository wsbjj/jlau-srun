#!/bin/sh
# 端到端自测：起 mock 门户 → 跑插件的 login / status / logout
#
# 用法: ./tests/mock_run.sh [path/to/lua]
set -e

LUA="${1:-lua}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
PORT="${MOCK_PORT:-18080}"

cd "$ROOT"
python3 tools/mock_portal.py --port "$PORT" > /tmp/jlau-mock.log 2>&1 &
MOCK_PID=$!
trap 'kill $MOCK_PID 2>/dev/null || true' EXIT INT TERM
sleep 1

export JLAU_SRUN_HTTP_BACKEND="${JLAU_SRUN_HTTP_BACKEND:-curl}"
JLAU_SRUN_TEXT="$(cat <<CONF
config jlau-srun 'main'
	option username '20261794'
	option password 'jlau-test-pass'
	option portal 'http://127.0.0.1:$PORT'
	option ac_id '4'
CONF
)"
export JLAU_SRUN_TEXT

fail=0
step() { printf '\n== %s ==\n' "$1"; }

step "login"
"$LUA" files/usr/bin/jlau-srun login --json || fail=1

step "status"
"$LUA" files/usr/bin/jlau-srun status || fail=1

step "logout"
"$LUA" files/usr/bin/jlau-srun logout || fail=1

step "status（应离线）"
"$LUA" files/usr/bin/jlau-srun status || true

step "probe"
"$LUA" files/usr/bin/jlau-srun probe || fail=1

printf '\n== 结果 ==\n'
if [ "$fail" -eq 0 ]; then echo "  全部通过"; else echo "  有失败项"; fi
exit "$fail"
