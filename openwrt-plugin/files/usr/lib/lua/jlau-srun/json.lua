--[[
  jlau-srun / json.lua
  极简 JSON 编解码（纯 Lua 5.1，编排对象/数组/字符串/数字/布尔/null）。
  足够解析深澜 JSONP 响应、rpcd 请求和状态文件；不追求完整 JSON5 特性。
]]

local M = {}

-- ---------------------------------------------------------------- encode
local encode_value

local function encode_string(s)
  s = s:gsub('[%z\1-\31\\"]', function(c)
    if c == '"' then return '\\"' end
    if c == "\\" then return "\\\\" end
    if c == "\n" then return "\\n" end
    if c == "\r" then return "\\r" end
    if c == "\t" then return "\\t" end
    return string.format("\\u%04x", c:byte())
  end)
  return '"' .. s .. '"'
end
M.encode_string = encode_string

local function is_array(t)
  local n = 0
  for k in pairs(t) do
    if type(k) ~= "number" then return false end
    n = n + 1
  end
  return n == #t
end

encode_value = function(v, depth)
  depth = depth or 0
  if depth > 20 then return "null" end
  local t = type(v)
  if v == nil then return "null" end
  if t == "boolean" then return v and "true" or "false" end
  if t == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return "null" end
    if v == math.floor(v) and math.abs(v) < 1e15 then
      return string.format("%d", v)
    end
    return string.format("%.14g", v)
  end
  if t == "string" then return encode_string(v) end
  if t ~= "table" then return "null" end
  local out = {}
  if is_array(v) then
    for i = 1, #v do out[i] = encode_value(v[i], depth + 1) end
    return "[" .. table.concat(out, ",") .. "]"
  end
  for k, val in pairs(v) do
    if type(k) == "string" or type(k) == "number" then
      out[#out + 1] = encode_string(tostring(k)) .. ":" .. encode_value(val, depth + 1)
    end
  end
  return "{" .. table.concat(out, ",") .. "}"
end

function M.encode(v) return encode_value(v) end

-- ---------------------------------------------------------------- decode
local function skip_ws(s, i)
  local _, j = s:find("^[ \t\r\n]*", i)
  return (j or i - 1) + 1
end

local decode_value

local function decode_string(s, i)
  -- s:sub(i,i) == '"'
  local buf = {}
  i = i + 1
  while true do
    local c = s:sub(i, i)
    if c == "" then error("json: unterminated string") end
    if c == '"' then return table.concat(buf), i + 1 end
    if c == "\\" then
      local e = s:sub(i + 1, i + 1)
      if e == "n" then buf[#buf + 1] = "\n"; i = i + 2
      elseif e == "t" then buf[#buf + 1] = "\t"; i = i + 2
      elseif e == "r" then buf[#buf + 1] = "\r"; i = i + 2
      elseif e == "b" then buf[#buf + 1] = "\b"; i = i + 2
      elseif e == "f" then buf[#buf + 1] = "\f"; i = i + 2
      elseif e == "u" then
        local hex = s:sub(i + 2, i + 5)
        local cp = tonumber(hex, 16) or 0
        i = i + 6
        if cp >= 0xD800 and cp <= 0xDBFF then
          local hex2 = s:sub(i + 2, i + 5)
          local lo = tonumber(hex2, 16)
          if hex2:sub(1, 2) == "\\u" or (lo and lo >= 0xDC00 and lo <= 0xDFFF) then
            i = i + 6
            cp = 0x10000 + (cp - 0xD800) * 1024 + (lo - 0xDC00)
          end
        end
        if cp < 0x80 then
          buf[#buf + 1] = string.char(cp)
        elseif cp < 0x800 then
          buf[#buf + 1] = string.char(0xC0 + math.floor(cp / 64), 0x80 + cp % 64)
        elseif cp < 0x10000 then
          buf[#buf + 1] = string.char(0xE0 + math.floor(cp / 4096), 0x80 + math.floor(cp / 64) % 64, 0x80 + cp % 64)
        else
          buf[#buf + 1] = string.char(0xF0 + math.floor(cp / 262144), 0x80 + math.floor(cp / 4096) % 64,
            0x80 + math.floor(cp / 64) % 64, 0x80 + cp % 64)
        end
      else
        buf[#buf + 1] = e
        i = i + 2
      end
    else
      buf[#buf + 1] = c
      i = i + 1
    end
  end
end

decode_value = function(s, i)
  i = skip_ws(s, i)
  local c = s:sub(i, i)
  if c == "{" then
    local obj = {}
    i = skip_ws(s, i + 1)
    if s:sub(i, i) == "}" then return obj, i + 1 end
    while true do
      i = skip_ws(s, i)
      if s:sub(i, i) ~= '"' then error("json: expected key at " .. i) end
      local k, ni = decode_string(s, i)
      i = skip_ws(s, ni)
      if s:sub(i, i) ~= ":" then error("json: expected ':' at " .. i) end
      local v
      v, i = decode_value(s, i + 1)
      obj[k] = v
      i = skip_ws(s, i)
      local d = s:sub(i, i)
      if d == "}" then return obj, i + 1 end
      if d ~= "," then error("json: expected ',' at " .. i) end
      i = i + 1
    end
  elseif c == "[" then
    local arr = {}
    i = skip_ws(s, i + 1)
    if s:sub(i, i) == "]" then return arr, i + 1 end
    while true do
      local v
      v, i = decode_value(s, i)
      arr[#arr + 1] = v
      i = skip_ws(s, i)
      local d = s:sub(i, i)
      if d == "]" then return arr, i + 1 end
      if d ~= "," then error("json: expected ',' at " .. i) end
      i = i + 1
    end
  elseif c == '"' then
    return decode_string(s, i)
  elseif s:sub(i, i + 3) == "true" then
    return true, i + 4
  elseif s:sub(i, i + 4) == "false" then
    return false, i + 5
  elseif s:sub(i, i + 3) == "null" then
    return nil, i + 4
  else
    local num = s:match("^-?%d+%.?%d*[eE]?[-+]?%d*", i)
    if not num or num == "" then error("json: unexpected char at " .. i .. ": " .. c) end
    return tonumber(num), i + #num
  end
end

function M.decode(s)
  local v, i = decode_value(s, 1)
  i = skip_ws(s, i)
  if i <= #s then error("json: trailing garbage at " .. i) end
  return v
end

function M.decode_safe(s)
  local ok, v = pcall(M.decode, s)
  if ok then return v end
  return nil, v
end

return M
