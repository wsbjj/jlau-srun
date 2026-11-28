#!/bin/sh
# 一键自检：语法 + 加密对拍 + 单元测试 + mock 门户端到端
#
# 用法: ./tests/run_all.sh [path/to/lua]
#   默认 ./tests/run_all.sh，退化为在 PATH 里找 lua / lua5.1
set -e

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
cd "$ROOT"

LUA="${1:-}"
if [ -z "$LUA" ]; then
	for c in lua lua5.1 lua5.3 lua5.4 luajit; do
		if command -v "$c" >/dev/null 2>&1; then LUA="$c"; break; fi
	done
fi
if [ -z "$LUA" ]; then
	echo "找不到 Lua 解释器，请传入路径: ./tests/run_all.sh /usr/bin/lua" >&2
	exit 1
fi
echo "Lua: $LUA"

echo "== 1. 语法检查 =="
for f in files/usr/bin/jlau-srun files/usr/lib/lua/jlau-srun/*.lua \
	files/usr/lib/lua/luci/controller/jlau-srun.lua \
	files/usr/lib/lua/luci/model/cbi/jlau-srun/main.lua tests/lua_smoke.lua; do
	case "$f" in
		files/usr/bin/jlau-srun|tests/*.lua|files/usr/lib/lua/jlau-srun/*.lua)
			"$LUA" -e "assert(loadfile('$f'))" || { echo "  语法错误: $f" >&2; exit 1; } ;;
		*)
			# LuCI 文件在 5.1 下也需可编译
			"$LUA" -e "assert(loadfile('$f'))" || { echo "  语法错误: $f" >&2; exit 1; } ;;
	esac
done
echo "  ok"

echo "== 2. 加密原语对拍（Lua vs Python 参考实现）=="
python3 tools/verify_crypto.py "$LUA"

echo "== 3. 单元测试 =="
"$LUA" tests/lua_smoke.lua

echo "== 4. mock 门户端到端 =="
./tests/mock_run.sh "$LUA"

echo
echo "全部通过 ✅"
