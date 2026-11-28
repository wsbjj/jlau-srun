--[[
  jlau-srun / config.lua
  读取 UCI 配置 /etc/config/jlau-srun（无 uci 依赖，自带极简解析器）。

  也支持测试用：环境变量 JLAU_SRUN_CONFIG 指向一个 JSON 文件，
  或 JLAU_SRUN_TEXT 直接给 ini 风格文本。
]]

local M = {}

M.DEFAULT = {
  enabled = "1",
  username = "",
  password = "",
  portal = "http://202.198.1.80",
  ac_id = "4",
  sso = "",
  interval = "30",
  retry_delay = "10",
  max_fail = "5",
  domain = "",
  os_name = "Windows 10",
  os_name_short = "Windows",
  double_stack = "0",
  log_level = "info",
  offline_recheck = "3",
  probe_url = "",
}

local CONFIG_PATH = "/etc/config/jlau-srun"

--- UCI 极简解析：只处理 `config x 'name'` + `option k 'v'` + `list`
function M.parse_uci(text)
  local sections = {}
  local cur
  for line in text:gmatch("[^\r\n]+") do
    local body = line:gsub("#.*$", "")
    local kw = body:match("^%s*(%a+)%s")
    if kw == "config" then
      local typ, name = body:match("^%s*config%s+(%S+)%s*(.*)$")
      cur = { type = typ, name = (name or ""):gsub("'", ""):gsub('"', ""), options = {} }
      sections[#sections + 1] = cur
    elseif kw == "option" and cur then
      local k, v = body:match("^%s*option%s+(%S+)%s+['\"]?(.-)['\"]?%s*$")
      if k then cur.options[k] = v end
    elseif kw == "list" and cur then
      local k, v = body:match("^%s*list%s+(%S+)%s+['\"]?(.-)['\"]?%s*$")
      if k then
        cur.options[k] = cur.options[k] or {}
        if type(cur.options[k]) == "table" then
          table.insert(cur.options[k], v)
        end
      end
    end
  end
  return sections
end

local function read_file(path)
  local f = io.open(path, "r")
  if not f then return nil end
  local data = f:read("*a")
  f:close()
  return data
end

--- 读取配置，返回扁平 table（值全是 string）
function M.load(path)
  path = path or os.getenv("JLAU_SRUN_CONFIG") or CONFIG_PATH
  local text = os.getenv("JLAU_SRUN_TEXT") or read_file(path)
  local cfg = {}
  for k, v in pairs(M.DEFAULT) do cfg[k] = v end
  if not text then return cfg, path, "配置文件不存在: " .. tostring(path) end

  if text:sub(1, 1) == "{" then
    local ok, json = pcall(require, "jlau-srun.json")
    if ok then
      local t = json.decode_safe(text)
      if type(t) == "table" then
        for k, v in pairs(t) do cfg[k] = tostring(v) end
      end
    end
    return cfg, path
  end

  local sections = M.parse_uci(text)
  for _, sec in ipairs(sections) do
    if sec.type == "jlau-srun" or sec.type == "srun" then
      for k, v in pairs(sec.options) do
        if type(v) == "string" then cfg[k] = v end
      end
    end
  end
  return cfg, path
end

function M.num(cfg, key, default)
  local v = tonumber(cfg[key])
  if v == nil then return default end
  return v
end

function M.bool(cfg, key, default)
  local v = cfg[key]
  if v == nil or v == "" then return default end
  v = tostring(v):lower()
  return v == "1" or v == "true" or v == "yes" or v == "on"
end

--- 账号 + 域后缀
function M.login_name(cfg)
  local user = cfg.username or ""
  local domain = cfg.domain or ""
  if domain ~= "" and user:find("@", 1, true) == nil then
    return user .. "@" .. domain
  end
  return user
end

return M
