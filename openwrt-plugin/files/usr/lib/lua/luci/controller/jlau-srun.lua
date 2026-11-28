module("luci.controller.jlau-srun", package.seeall)

function index()
	if not nixio.fs.access("/etc/config/jlau-srun") then
		return
	end

	local page = entry({"admin", "services", "jlau-srun"}, cbi("jlau-srun/main"), _("校园网自动登录"), 60)
	page.dependent = true
	page.acl_depends = { "luci-app-jlau-srun" }

	entry({"admin", "services", "jlau-srun", "login"}, post("action_login")).leaf = true
	entry({"admin", "services", "jlau-srun", "logout"}, post("action_logout")).leaf = true
	entry({"admin", "services", "jlau-srun", "status"}, call("action_status")).leaf = true
end

--- CSRF 校验：LuCI 新版由 luci.csrf 提供，旧版退化为 token 比对
local function _csrf_ok()
	local tok = luci.http.formvalue("token")
	if not tok then
		-- 允许放在 header 里（前端 fetch 用 X-CSRF-Token）
		tok = luci.http.header and luci.http.header("X-CSRF-Token") or nil
	end
	local ok, csrf = pcall(require, "luci.csrf")
	if ok and csrf and csrf.check then
		return csrf.check(tok)
	end
	local sess = luci.dispatcher.context and luci.dispatcher.context.authsession
	local expect = sess and sess.token
	return expect ~= nil and tok == expect
end

local function run(cmd)
	local fp = io.popen(cmd .. " 2>&1")
	if not fp then
		return 1, "执行失败"
	end
	local out = fp:read("*a") or ""
	local ok = fp:close()
	return ok and 0 or 1, out
end

local function json_escape(s)
	return (tostring(s):gsub('[%z\1-\31\\"]', function(c)
		if c == '"' then return '\\"' end
		if c == "\\" then return "\\\\" end
		if c == "\n" then return "\\n" end
		return string.format("\\u%04x", c:byte())
	end))
end

function action_status()
	local _, out = run("/usr/bin/lua /usr/bin/jlau-srun status --json")
	luci.http.prepare_content("application/json")
	luci.http.write(out ~= "" and out or '{"error":"no output"}')
end

function action_login()
	if not _csrf_ok() then
		luci.http.status(403, "Forbidden")
		luci.http.prepare_content("application/json")
		luci.http.write('{"code":403,"output":"CSRF 校验失败，请刷新页面重试"}')
		return
	end
	local code, out = run("/usr/bin/lua /usr/bin/jlau-srun login")
	luci.http.prepare_content("application/json")
	luci.http.write(string.format('{"code":%d,"output":"%s"}', code, json_escape(out)))
end

function action_logout()
	if not _csrf_ok() then
		luci.http.status(403, "Forbidden")
		luci.http.prepare_content("application/json")
		luci.http.write('{"code":403,"output":"CSRF 校验失败，请刷新页面重试"}')
		return
	end
	local code, out = run("/usr/bin/lua /usr/bin/jlau-srun logout")
	luci.http.prepare_content("application/json")
	luci.http.write(string.format('{"code":%d,"output":"%s"}', code, json_escape(out)))
end
