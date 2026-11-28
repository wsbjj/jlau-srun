--[[
  jlau-srun / log.lua
  日志：同时写 syslog（logger）和文件 /tmp/jlau-srun.log，避免路由器 flash 写入。
]]

local M = {}

local LEVELS = { debug = 10, info = 20, warn = 30, error = 40 }
local FILE = "/tmp/jlau-srun.log"
local TAG = "jlau-srun"
local max_level = 20
local use_syslog = true

local function syslog(level, msg)
  if not use_syslog then return end
  local p = io.popen(string.format("logger -t %s -p daemon.%s %s 2>/dev/null",
    TAG, level == "warn" and "warning" or level, ("'" .. msg:gsub("'", "") .. "'")))
  if p then p:close() end
end

local function filelog(level, msg)
  local f = io.open(FILE, "a")
  if not f then return end
  local t = os.date("%Y-%m-%dT%H:%M:%S")
  f:write(string.format("%s %-5s %s\n", t, level, msg))
  f:close()
end

function M.setup(level, opts)
  max_level = LEVELS[tostring(level or "info")] or 20
  if opts then
    FILE = opts.file or FILE
    if opts.syslog ~= nil then use_syslog = opts.syslog end
  end
end

local function emit(level, fmt, ...)
  if (LEVELS[level] or 20) < max_level then return end
  local msg = select("#", ...) > 0 and string.format(fmt, ...) or tostring(fmt)
  filelog(level, msg)
  if (LEVELS[level] or 20) >= 30 then syslog(level, msg) end
end

function M.debug(fmt, ...) emit("debug", fmt, ...) end
function M.info(fmt, ...) emit("info", fmt, ...) end
function M.warn(fmt, ...) emit("warn", fmt, ...) end
function M.error(fmt, ...) emit("error", fmt, ...) end

function M.path() return FILE end

function M.tail(n)
  n = n or 40
  local f = io.open(FILE, "r")
  if not f then return {} end
  local lines = {}
  for line in f:lines() do
    lines[#lines + 1] = line
    if #lines > n then table.remove(lines, 1) end
  end
  f:close()
  return lines
end

return M
