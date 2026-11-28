--[[
  LuCI 配置页：服务 → 校园网自动登录
]]

local m, s, o

m = Map("jlau-srun", translate("校园网自动登录"),
	translate("吉林农业大学深澜 SRun 认证客户端。守护进程检测到断网后自动重新登录。"))

m.on_after_commit = function(self)
	luci.sys.call("/etc/init.d/jlau-srun restart >/dev/null 2>&1")
end

-- ---------------------------------------------------------------- 运行状态
s = m:section(TypedSection, "jlau-srun", translate("运行状态"))
s.anonymous = true
s.addremove = false
s.template = "cbi/tblsection"

local function shell_json(cmd)
	return luci.sys.exec(cmd .. " 2>/dev/null") or ""
end

o = s:option(DummyValue, "_status", translate("状态"))
o.rawhtml = true
o.cfgvalue = function(self, section)
	local r = shell_json("/usr/bin/lua /usr/bin/jlau-srun status --json")
	local online = r:find('"online":true', 1, true) ~= nil
	local net = r:find('"internet":true', 1, true) ~= nil
	local ip = r:match('"ip":"([^"]*)"') or ""
	local user = r:match('"user":"([^"]*)"') or ""

	local html = string.format('<span style="color:%s;font-weight:bold">%s</span>',
		online and "green" or "red", online and translate("已登录") or translate("未登录"))
	html = html .. string.format(' &nbsp;·&nbsp; %s: <b>%s</b>',
		translate("外网"), net and translate("通") or translate("不通"))
	if ip ~= "" then
		html = html .. string.format(' &nbsp;·&nbsp; IP: <b>%s</b>', ip)
	end
	if user ~= "" then
		html = html .. string.format(' &nbsp;·&nbsp; %s: <b>%s</b>', translate("账号"), user)
	end
	return html
end

o = s:option(DummyValue, "_actions", translate("操作"))
o.rawhtml = true
o.cfgvalue = function(self, section)
	local token = ""
	local ok, csrf = pcall(require, "luci.csrf")
	if ok and csrf and csrf.token then
		token = csrf.token() or ""
	end
	local base = luci.dispatcher.build_url("admin", "services", "jlau-srun")
	return string.format([==[
<div id="jlau-actions">
  <button class="cbi-button cbi-button-apply" onclick="jlauAct('login')">%(login)s</button>
  <button class="cbi-button cbi-button-reset" onclick="jlauAct('logout')">%(logout)s</button>
  <button class="cbi-button" onclick="location.reload()">%(refresh)s</button>
  <span id="jlau-result" style="margin-left:1em"></span>
</div>
<script type="text/javascript">//<![CDATA[
function jlauAct(act) {
  var out = document.getElementById('jlau-result');
  out.textContent = '...';
  fetch('%(base)s/' + act, {
    method: 'POST',
    headers: { 'X-CSRF-Token': '%(token)s' }
  }).then(function (r) { return r.json(); }).then(function (j) {
    out.textContent = (j.output || '').trim();
  }).catch(function (e) { out.textContent = String(e); });
}
//]]></script>
]==], {
		login = translate("立即登录"),
		logout = translate("下线"),
		refresh = translate("刷新"),
		base = base,
		token = token,
	})
end

o = s:option(DummyValue, "_devices", translate("在线设备"))
o.rawhtml = true
o.cfgvalue = function(self, section)
	local r = shell_json("/usr/bin/lua /usr/bin/jlau-srun devices")
	if r == "" then
		return luci.util.pcdata(translate("（需要账号密码，且自助服务 :8800 可达）"))
	end
	return "<pre style='white-space:pre-wrap'>" .. luci.util.pcdata(r) .. "</pre>"
end

o = s:option(DummyValue, "_log", translate("最近日志"))
o.rawhtml = true
o.cfgvalue = function(self, section)
	local r = shell_json("/usr/bin/lua /usr/bin/jlau-srun log 20")
	if r == "" then
		return luci.util.pcdata(translate("暂无日志"))
	end
	return "<pre style='white-space:pre-wrap;max-height:16em;overflow:auto'>" .. luci.util.pcdata(r) .. "</pre>"
end

-- ---------------------------------------------------------------- 账号
s = m:section(TypedSection, "jlau-srun", translate("账号"))
s.anonymous = true
s.addremove = false

o = s:option(Flag, "enabled", translate("启用"))
o.default = "1"
o.rmempty = false

o = s:option(Value, "username", translate("学号"))
o.datatype = "string"
o.rmempty = false
o.placeholder = "20261794"

o = s:option(Value, "password", translate("密码"))
o.password = true
o.rmempty = false

o = s:option(Value, "domain", translate("账号域后缀"))
o.placeholder = translate("留空")
o.description = translate("部分部署要求 user@domain 形式，留空则不拼接。")

-- ---------------------------------------------------------------- 门户
s = m:section(TypedSection, "jlau-srun", translate("门户"))
s.anonymous = true
s.addremove = false

o = s:option(Value, "portal", translate("门户地址"))
o.default = "http://202.198.1.80"
o.datatype = "string"
o.rmempty = false

o = s:option(Value, "ac_id", translate("接入点 ac_id"))
o.default = "4"
o.datatype = "uinteger"
o.rmempty = false

o = s:option(Value, "sso", translate("自助服务地址"))
o.placeholder = "http://202.198.1.80:8800"
o.description = translate("留空则按门户主机 :8800 推导，用于查看在线设备。")

-- ---------------------------------------------------------------- 守护
s = m:section(TypedSection, "jlau-srun", translate("守护参数"))
s.anonymous = true
s.addremove = false

o = s:option(Value, "interval", translate("检测间隔（秒）"))
o.default = "30"
o.datatype = "range(5,3600)"

o = s:option(Value, "retry_delay", translate("重试退避（秒）"))
o.default = "10"
o.datatype = "range(3,600)"

o = s:option(Value, "max_fail", translate("失败上限"))
o.default = "5"
o.datatype = "range(1,100)"
o.description = translate("连续失败达到该次数后，退避时间按 重试退避 × 次数 递增，最多 300 秒。")

o = s:option(Value, "offline_recheck", translate("断网确认次数"))
o.default = "3"
o.datatype = "range(1,20)"
o.description = translate("连续检测到断网多少次才发起登录，避免误判。")

o = s:option(ListValue, "log_level", translate("日志级别"))
o:value("debug", "debug")
o:value("info", "info")
o:value("warn", "warn")
o:value("error", "error")
o.default = "info"

return m
