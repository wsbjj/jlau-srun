--[[
  jlau-srun / client.lua
  深澜 SRun 门户客户端（吉林农业大学 http://202.198.1.80）。

  接口：
    get_challenge(username)      -> {challenge, client_ip, ...}
    rad_user_info()              -> 在线会话信息
    login(username, password)    -> {ok, message, ip, error, raw}
    logout()                     -> 走 rad_user_dm（-- 门户 logout 对在线会话常回 login_error）
    devices()                    -> 自助服务 :8800 在线设备表（可选）

  所有 HTTP 都通过 http.lua，网络失败返回 ok=false 而不是抛异常。
]]

local core = require("jlau-srun.core")
local http = require("jlau-srun.http")
local log = require("jlau-srun.log")

local M = {}

local CGI = "/cgi-bin"
local N_PARAM = "200"
local TYPE_PARAM = "1"

local ERROR_ZH = {
  ["ok"] = "成功",
  [""] = "成功",
  login_error = "登录失败",
  logout_error = "下线失败",
  password_error = "账号或密码错误",
  chksum_error = "校验和错误（加密链路不匹配）",
  sign_error = "签名校验失败",
  info_error = "info 解密失败",
  ip_already_online_error = "该 IP 已在线",
  not_online_error = "该 IP 当前不在线",
  user_not_found = "用户不存在",
  no_response_data_error = "AC/Radius 无响应（多为该 IP 已在线）",
  E2901 = "账号或密码错误",
  E2902 = "账号已欠费",
  E2903 = "账号已停机",
  E2904 = "账号被禁用",
  E2553 = "密码错误次数过多，账号被锁",
  E2606 = "IP 已被其他账号绑定",
  E2610 = "在线设备数超限",
}

function M.error_zh(key)
  return ERROR_ZH[tostring(key or "")] or ("未知错误: " .. tostring(key))
end

--- 构造函数
function M.new(cfg)
  local self = {
    portal = (cfg.portal or "http://202.198.1.80"):gsub("/+$", ""),
    sso = cfg.sso or "",
    ac_id = tostring(cfg.ac_id or "4"),
    timeout = tonumber(cfg.timeout) or 8,
    ua = cfg.ua or "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      .. "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
    os_name = cfg.os_name or "Windows 10",
    os_name_short = cfg.os_name_short or "Windows",
    double_stack = tostring(cfg.double_stack or "0"),
    hmd5_mode = cfg.hmd5_mode or "hmac",
    -- 多网卡：interface 为设备名（curl --interface），bind_ip 为本地源地址
    interface = cfg.interface or "",
    bind_ip = cfg.bind_ip or "",
  }
  if self.sso == "" then
    local host = self.portal:match("^https?://([^:/]+)")
    if host then self.sso = "http://" .. host .. ":8800" end
  end
  return setmetatable(self, { __index = M })
end

local function qs(pairs)
  local out = {}
  for _, kv in ipairs(pairs) do
    if kv[2] ~= nil then
      out[#out + 1] = kv[1] .. "=" .. http.urlencode(kv[2])
    end
  end
  return table.concat(out, "&")
end

function M:_get(path, params)
  local url = self.portal .. path
  if params and #params > 0 then url = url .. "?" .. qs(params) end
  return http.get(url, {
    ua = self.ua,
    timeout = self.timeout,
    interface = self.interface,
    bind_ip = self.bind_ip,
  })
end

function M:get_challenge(username)
  local res, err = self:_get(CGI .. "/get_challenge", {
    { "callback", "cb" },
    { "username", username },
    { "ip", "" },
  })
  if not res then return nil, err end
  local v, perr = http.parse_jsonp(res.body)
  if not v then return nil, perr end
  if v.error and v.error ~= "" and v.error ~= "ok" then
    return nil, M.error_zh(v.error) .. " (" .. tostring(v.error_msg or "") .. ")"
  end
  if not v.challenge or v.challenge == "" then
    return nil, "challenge 为空"
  end
  return v
end

function M:rad_user_info()
  local res = self:_get(CGI .. "/rad_user_info", { { "callback", "cb" } })
  if not res then return { error = "network" } end
  local v = http.parse_jsonp(res.body)
  return v or { error = "parse" }
end

function M:is_online()
  local info = self:rad_user_info()
  return info.error == "ok" and (info.online_ip or "") ~= "", info
end

--- 登录
function M:login(username, password)
  if not username or username == "" then
    return { ok = false, error = "no_user", message = "未配置账号" }
  end
  local ch, err = self:get_challenge(username)
  if not ch then
    return { ok = false, error = "challenge", message = "获取 challenge 失败: " .. tostring(err) }
  end

  local token = ch.challenge
  local ip = ch.client_ip or ch.online_ip or ""
  if ip == "" then
    return { ok = false, error = "no_ip", message = "未取到本机校园网 IP（是否已连上校园网？）" }
  end

  local hmd5
  if self.hmd5_mode == "concat" then
    hmd5 = core.md5_concat_hex(password, token)
  else
    hmd5 = core.hmac_md5_hex(token, password)
  end
  local info = core.build_info(username, password, ip, self.ac_id, token)
  local chksum = core.build_chksum(token, username, hmd5, self.ac_id, ip, N_PARAM, TYPE_PARAM, info)

  local res, gerr = self:_get(CGI .. "/srun_portal", {
    { "action", "login" },
    { "username", username },
    { "password", "{MD5}" .. hmd5 },
    { "ac_id", self.ac_id },
    { "ip", ip },
    { "chksum", chksum },
    { "info", info },
    { "n", N_PARAM },
    { "type", TYPE_PARAM },
    { "os", self.os_name },
    { "name", self.os_name_short },
    { "double_stack", self.double_stack },
    { "callback", "cb" },
  })
  if not res then
    return { ok = false, error = "network", ip = ip, message = "登录请求失败: " .. tostring(gerr) }
  end

  local v = http.parse_jsonp(res.body)
  if not v then
    return { ok = false, error = "parse", ip = ip, message = "响应无法解析: " .. tostring(res.body):sub(1, 120) }
  end

  local e = tostring(v.error or "")
  local suc = tostring(v.suc_msg or "")
  local ploy = tostring(v.ploy_msg or "")
  local emsg = tostring(v.error_msg or "")

  if e == "" or e == "ok" then
    if suc:find("already") then
      return { ok = true, error = suc, ip = ip, message = "该 IP 已在线，无需重复登录", raw = v }
    end
    local msg = (ploy == "" or ploy:sub(1, 5) == "E0000") and "登录成功" or ploy
    return { ok = true, error = e, ip = ip, message = msg, raw = v }
  end

  -- 该 IP 已有计费会话时 AC 可能不回数据，回查在线状态
  if emsg == "no_response_data_error" or e == "login_error" then
    local online, info_now = self:is_online()
    if online and ((info_now.online_ip or "") == ip or (info_now.online_ip or "") == "") then
      return {
        ok = true, error = e, ip = ip, raw = v,
        message = "该 IP 已有在线会话（" .. tostring(info_now.user_name or "") .. "）",
      }
    end
  end

  local key = emsg ~= "" and emsg or e
  return { ok = false, error = key, ip = ip, raw = v, message = M.error_zh(key) }
end

--- 下线：门户 logout 对"本机计费会话"常回 login_error，改走 rad_user_dm
function M:logout(username)
  local info = self:rad_user_info()
  local online = info.error == "ok"
  local user = info.user_name or username or ""
  local ip = info.online_ip or ""

  if online and user ~= "" and ip ~= "" then
    local t = os.time()
    local unbind = "0"
    local sign = core.sha1_hex(tostring(t) .. user .. ip .. unbind .. tostring(t))
    local res, err = self:_get(CGI .. "/rad_user_dm", {
      { "ip", ip },
      { "username", user },
      { "time", tostring(t) },
      { "unbind", unbind },
      { "sign", sign },
      { "callback", "cb" },
    })
    if not res then return { ok = false, message = "下线请求失败: " .. tostring(err) } end
    local v = http.parse_jsonp(res.body) or {}
    if v.error == "ok" or v.error == nil or v.error == "" then
      return { ok = true, message = "已下线 " .. ip }
    end
    return { ok = false, message = "下线失败: " .. M.error_zh(v.error) }
  end

  return { ok = true, message = "当前已离线，无需下线" }
end

--- 自助服务在线设备表（:8800），解析「在线信息」表格
--- @return table|nil rows, string|nil err
function M:devices(username, password)
  if not username or username == "" then return nil, "未配置账号" end
  local data = core.sso_data(username, password)
  local url = self.sso .. "/site/sso?data=" .. http.urlencode(data)

  local res, err = http.get(url, { ua = self.ua, timeout = self.timeout })
  if not res then return nil, "SSO 请求失败: " .. tostring(err) end

  -- 优先用后端回传的 Set-Cookie，其次从 body 里兜底嗅探
  local sid
  for _, c in ipairs(res.cookies or {}) do
    local v = c:match("^PHPSESSID_8800=(.+)$")
    if v then sid = v end
  end
  if not sid then
    for v in (res.body or ""):gmatch("PHPSESSID_8800=([%w]+)") do sid = v end
  end
  if not sid then return nil, "SSO 未拿到会话（账号密码或 :8800 可达性）" end

  local res2, err2 = http.get(self.sso .. "/home", {
    ua = self.ua, timeout = self.timeout,
    headers = { ["Cookie"] = "PHPSESSID_8800=" .. sid },
  })
  if not res2 then return nil, "读取在线信息失败: " .. tostring(err2) end

  local rows = {}
  local body = res2.body or ""
  for tr in body:gmatch("<tr[^>]*>(.-)</tr>") do
    local cells = {}
    for td in tr:gmatch("<td[^>]*>(.-)</td>") do
      local txt = td:gsub("<[^>]+>", ""):gsub("&nbsp;", " "):gsub("^%s+", ""):gsub("%s+$", "")
      cells[#cells + 1] = txt
    end
    if #cells >= 6 and cells[1]:match("^%d+$") then
      rows[#rows + 1] = {
        user = cells[1], ip = cells[2], ipv6 = cells[3] or "",
        since = cells[4] or "", traffic = cells[5] or "",
        duration = cells[6] or "", mac = cells[7] or "",
      }
    end
  end
  if #rows == 0 then
    return nil, "页面里没有解析到在线设备（可能表格结构变化或当前无在线会话）"
  end
  return rows, nil
end

--- 外网连通性探测（约 204 探测点 + 门户劫持识别）
--- @param timeout number
--- @param custom string|nil 逗号分隔的自定义探测地址
function M.internet_ok(timeout, custom, interface, bind_ip)
  local probes = {}
  if custom and custom ~= "" then
    for u in custom:gmatch("[^,%s]+") do probes[#probes + 1] = u end
  end
  if #probes == 0 then
    probes = {
      "http://connect.rom.miui.com/generate_204",
      "http://captive.apple.com/hotspot-detect.html",
      "http://www.baidu.com/favicon.ico",
    }
  end
  for _, url in ipairs(probes) do
    local res = http.get(url, {
      timeout = timeout or 4,
      ua = "jlau-srun/1.0",
      interface = interface or "",
      bind_ip = bind_ip or "",
    })
    if res and res.status and res.status >= 200 and res.status < 400 then
      local body = (res.body or ""):lower()
      if not (body:find("<html", 1, true) and (body:find("login", 1, true) or body:find("认证", 1, true))) then
        return true
      end
    end
  end
  return false
end

return M
