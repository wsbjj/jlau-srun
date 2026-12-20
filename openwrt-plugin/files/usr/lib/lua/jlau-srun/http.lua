--[[
  jlau-srun / http.lua
  极简 HTTP 客户端，为路由器上「零/低依赖」设计。

  后端优先级（自动探测，可用 JLAU_SRUN_HTTP_BACKEND 强制指定）：
    1. luasocket        —— 若有 lua-socket（推荐，无进程开销）
    2. uclient-fetch    —— OpenWrt base 自带
    3. wget (busybox)   —— 兜底
    4. curl             —— 兜底

  只支持 GET；返回 body 字符串。门户是纯 http，无需 TLS。
]]

local M = {}

local function shell_quote(s)
  return "'" .. tostring(s):gsub("'", "'\\''") .. "'"
end

local function which(cmd)
  local p = io.popen("command -v " .. cmd .. " 2>/dev/null")
  if not p then return nil end
  local path = p:read("*l")
  p:close()
  if path and path ~= "" then return path end
  return nil
end

local backend_cache

local function detect_backend()
  if backend_cache then return backend_cache end
  if os.getenv("JLAU_SRUN_HTTP_BACKEND") then
    backend_cache = os.getenv("JLAU_SRUN_HTTP_BACKEND")
    return backend_cache
  end
  local ok = pcall(require, "socket")
  if ok then
    backend_cache = "luasocket"
  elseif which("uclient-fetch") then
    backend_cache = "uclient-fetch"
  elseif which("wget") then
    backend_cache = "wget"
  elseif which("curl") then
    backend_cache = "curl"
  else
    backend_cache = "none"
  end
  return backend_cache
end

M.detect_backend = detect_backend

-- ---------------------------------------------------------------- luasocket
local function luasocket_get(url, opts, timeout)
  local socket = require("socket")
  local rest, hostport = url:match("^https?://([^/]+)(.*)$")
  if not rest then return nil, "URL 非法: " .. tostring(url) end
  local host, port = rest:match("^([^:]+):(%d+)$")
  if not host then
    host, port = rest, "80"
    if url:find("^https://") then port = "443" end
  end
  local path = hostport
  if path == "" then path = "/" end

  local tcp = socket.tcp()
  tcp:settimeout(timeout)
  if opts.bind_ip and opts.bind_ip ~= "" then
    local bok, berr = tcp:bind(opts.bind_ip, 0)
    if not bok then
      tcp:close()
      return nil, "绑定本地地址失败 " .. tostring(opts.bind_ip) .. " " .. tostring(berr)
    end
  end
  local ok, err = tcp:connect(host, tonumber(port))
  if not ok then return nil, "连接失败 " .. host .. ":" .. port .. " " .. tostring(err) end

  local req = {
    "GET " .. path .. " HTTP/1.0",
    "Host: " .. host,
    "User-Agent: " .. (opts.ua or "jlau-srun/1.0"),
    "Accept: */*",
    "Connection: close",
  }
  for k, v in pairs(opts.headers or {}) do
    req[#req + 1] = k .. ": " .. v
  end
  req[#req + 1] = ""
  req[#req + 1] = ""
  tcp:send(table.concat(req, "\r\n"))

  local chunks = {}
  while true do
    local chunk, rerr, partial = tcp:receive(8192)
    if chunk then
      chunks[#chunks + 1] = chunk
    elseif partial and #partial > 0 then
      chunks[#chunks + 1] = partial
      break
    else
      if rerr ~= "closed" then
        tcp:close()
        return nil, "读取失败: " .. tostring(rerr)
      end
      break
    end
  end
  tcp:close()

  local raw = table.concat(chunks)
  local head, body = raw:match("^(.-)\r\n\r\n(.*)$")
  if not head then return nil, "响应格式异常" end
  local status = tonumber(head:match("^HTTP/%d%.%d%s+(%d+)"))
  local chunked = head:lower():find("transfer%-encoding:%s*chunked") ~= nil
  if chunked then
    local out = {}
    local i = 1
    while true do
      local nl = body:find("\r\n", i)
      if not nl then break end
      local size = tonumber(body:sub(i, nl - 1), 16)
      if not size or size == 0 then break end
      out[#out + 1] = body:sub(nl + 2, nl + 1 + size)
      i = nl + 2 + size + 2
    end
    body = table.concat(out)
  end
  local cookies = {}
  for v in head:gmatch("[Ss]et%-[Cc]ookie:%s*([^\r\n]+)") do
    local kv = v:match("^([^;]+)")
    if kv then cookies[#cookies + 1] = kv end
  end
  return { status = status or 0, body = body, cookies = cookies }, nil
end

-- ------------------------------------------------------------- popen 后端
-- 说明：门户是纯 http，这里只关心「拿到 body」和「HTTP 状态码大致是否成功」。
-- curl 可用 -w 取真实状态码；wget/uclient-fetch 用退出码判定（非 0 视为失败）。
local function popen_get(url, opts, timeout, forced_backend)
  local backend = forced_backend or detect_backend()
  local t = tostring(math.max(1, math.floor(tonumber(timeout) or 8)))
  local ua_raw = opts.ua or "jlau-srun/1.0"
  local ua = shell_quote(ua_raw)
  local cmd
  local with_status = false
  local with_headers = false

  local hdr_args = {}
  for k, v in pairs(opts.headers or {}) do
    hdr_args[#hdr_args + 1] = k .. ": " .. tostring(v):gsub("'", "")
  end

  if backend == "uclient-fetch" then
    local extra = ""
    for _, h in ipairs(hdr_args) do
      extra = extra .. " --header=" .. shell_quote(h)
    end
    cmd = string.format("uclient-fetch -T %s -O - --user-agent=%s%s %s 2>/dev/null",
      t, ua, extra, shell_quote(url))
  elseif backend == "wget" then
    local extra = ""
    for _, h in ipairs(hdr_args) do
      extra = extra .. " --header=" .. shell_quote(h)
    end
    cmd = string.format("wget -T %s -O - --header=%s%s %s 2>/dev/null",
      t, shell_quote("User-Agent: " .. ua_raw:gsub("'", "")), extra, shell_quote(url))
  elseif backend == "curl" then
    local extra = ""
    for _, h in ipairs(hdr_args) do
      extra = extra .. " -H " .. shell_quote(h)
    end
    local iface_arg = ""
    if opts.interface and opts.interface ~= "" then
      iface_arg = " --interface " .. shell_quote(opts.interface)
    end
    -- -D - 把响应头打到 stdout，随后跟 body 和状态码，便于拿到 Set-Cookie
    cmd = string.format("curl -sS -m %s -A %s%s -D - -w '\\n%%{http_code}'%s %s 2>/dev/null",
      t, ua, extra, iface_arg, shell_quote(url))
    with_status = true
    with_headers = true
  else
    return nil, "没有可用的 HTTP 后端（缺 luasocket / uclient-fetch / wget / curl）"
  end

  local p = io.popen(cmd)
  if not p then return nil, "命令执行失败: " .. cmd end
  local body = p:read("*a") or ""
  local ok = p:close()

  local status = ok and 200 or 0
  local cookies = {}

  if with_status then
    local code = body:match("(%d%d%d)$")
    if code then
      status = tonumber(code) or 0
      body = body:sub(1, #body - 3):gsub("^\n", "")
    else
      status = ok and 200 or 0
    end
  end

  if with_headers then
    -- 去掉 curl -D 打出的响应头块（可能有多段，取最后一段的 Set-Cookie）
    local rest = body
    while true do
      local hdrs, after = rest:match("^(HTTP/[^\n]*\r?\n.-)\r?\n\r?\n(.*)$")
      if not hdrs then break end
      for v in hdrs:gmatch("[Ss]et%-[Cc]ookie:%s*([^\r\n]+)") do
        local kv = v:match("^([^;]+)")
        if kv then cookies[#cookies + 1] = kv end
      end
      rest = after
    end
    body = rest
  end

  if status == 0 or status >= 400 then
    return { status = status, body = body, cookies = cookies }, "HTTP " .. tostring(status)
  end
  return { status = status, body = body, cookies = cookies }, nil
end

--- GET
--- @param url string
--- @param opts table|nil {ua=, timeout=}
--- @return table|nil {status=, body=}, string|nil err
function M.get(url, opts)
  opts = opts or {}
  local timeout = opts.timeout or 8
  if opts.interface and opts.interface ~= "" then
    -- 指定网卡时必须能强制出口：curl --interface 最可靠（按设备名绑定）
    if which("curl") then
      return popen_get(url, opts, timeout, "curl")
    end
    if pcall(require, "socket") then
      return luasocket_get(url, opts, timeout)
    end
    return nil, "多网卡绑定需要 curl（opkg install curl）"
  end
  local backend = detect_backend()
  if backend == "luasocket" then
    return luasocket_get(url, opts, timeout)
  end
  return popen_get(url, opts, timeout, backend)
end

-- ---------------------------------------------------------------- 工具函数
function M.urlencode(s)
  return (tostring(s):gsub("[^%w%-%.%_%~]", function(c)
    return string.format("%%%02X", c:byte())
  end))
end

--- 解析 `cb({...})` / 纯 JSON
function M.parse_jsonp(text)
  local json = require("jlau-srun.json")
  if type(text) ~= "string" or text == "" then return nil, "空响应" end
  local s = text:find("{", 1, true)
  local e = text:match(".*()}")
  if not s or not e then return nil, "非 JSON 响应: " .. text:sub(1, 80) end
  local ok, v = pcall(json.decode, text:sub(s, e))
  if not ok then return nil, "JSON 解析失败: " .. tostring(v) end
  return v, nil
end

return M
