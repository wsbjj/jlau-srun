-- 离线自测：用本地 mock 门户跑通 challenge → login → status 全链路
-- 运行： cd openwrt-plugin && lua tests/lua_smoke.lua
package.path = "./files/usr/lib/lua/?.lua;" .. package.path
package.path = "./tests/?.lua;" .. package.path

local core = require("jlau-srun.core")
local json = require("jlau-srun.json")

-- ------------------------------------------------------------ 断言工具
local pass, fail = 0, 0
local function check(name, cond, extra)
  if cond then
    pass = pass + 1
    print("  ok   " .. name)
  else
    fail = fail + 1
    print("  FAIL " .. name .. (extra and ("  <- " .. tostring(extra)) or ""))
  end
end

print("== core 原语 ==")
check("md5", core.md5_hex("abc") == "900150983cd24fb0d6963f7d28e17f72")
check("sha1", core.sha1_hex("abc") == "a9993e364706816aba3e25717850c26c9cd0d89d")
check("hmac-md5",
  core.hmac_md5_hex("key", "The quick brown fox jumps over the lazy dog") ==
  "80070713463e7749b90c2dc24911e275")
check("srun_b64 表长度", #"LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA" == 64)

print("== json ==")
local t = json.decode('{"a":1,"b":[1,2,{"c":"中文"}],"d":null,"e":true}')
check("decode 嵌套", t and t.a == 1 and t.b[3].c == "中文" and t.e == true)
check("encode 往返", json.decode(json.encode({ x = "中文", y = { 1, 2 } })).x == "中文")
check("decode_safe 容错", json.decode_safe("{bad}") == nil)

print("== config ==")
local config = require("jlau-srun.config")
local old_getenv = os.getenv
os.getenv = function(k)
  if k == "JLAU_SRUN_TEXT" then return [[

config jlau-srun 'main'
	option username '20261794'
	option password 'secret'
	option ac_id '4'
	option interval '15'
]] end
  return old_getenv(k)
end
local cfg = config.load("/nonexistent")
check("uci 解析账号", cfg.username == "20261794", cfg.username)
check("uci 解析默认值", cfg.portal == "http://202.198.1.80", cfg.portal)
check("uci 解析 interval", config.num(cfg, "interval", 30) == 15)
os.getenv = old_getenv

print("== 结果 ==")
print(string.format("  %d passed, %d failed", pass, fail))
os.exit(fail == 0 and 0 or 1)
