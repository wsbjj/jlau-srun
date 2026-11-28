--[[
  jlau-srun / core.lua
  吉林农业大学校园网（深澜 SRun）认证原语 —— 纯 Lua 5.1 实现。

  设计约束（针对 Phicomm K2P / MediaTek MT7621 / OpenWrt 22.03）：
    * 不依赖 bit / bit32 / luasocket / openssl，只用 Lua 5.1 标准库；
    * 32 位运算用 4bit 查表 + 算术移位模拟，单次登录耗时 < 50ms；
    * 与门户 /static/js/jquery.srun.portal.js 逐字节一致（UTF-16 charCode 语义）。

  导出：
    core.md5_hex(s)                      -> hex
    core.sha1_hex(s)                     -> hex
    core.hmac_md5_hex(key, msg)          -> hex
    core.md5_concat_hex(msg, key)        -> hex
    core.xencode(data, key)              -> 二进制串（XXTEA）
    core.b64(bytes, alphabet)            -> base64 文本
    core.srun_b64(bytes)                 -> 深澜换表 base64
    core.build_info(u, p, ip, acid, token)-> "{SRBX1}...."
    core.build_chksum(...)               -> hex
]]

local floor = math.floor
local M = {}

-- ===========================================================================
-- 1. 32 位无符号运算（Lua 5.1 没有位运算）
-- ===========================================================================
local ANDT, ORT, XORT = {}, {}, {}
do
  for a = 0, 15 do
    ANDT[a], ORT[a], XORT[a] = {}, {}, {}
    for b = 0, 15 do
      local ra, ro, rx = 0, 0, 0
      local bit, x, y = 1, a, b
      for _ = 1, 4 do
        local xb, yb = x % 2, y % 2
        if xb == 1 and yb == 1 then ra = ra + bit end
        if xb == 1 or yb == 1 then ro = ro + bit end
        if xb ~= yb then rx = rx + bit end
        x, y, bit = (x - xb) / 2, (y - yb) / 2, bit * 2
      end
      ANDT[a][b], ORT[a][b], XORT[a][b] = ra, ro, rx
    end
  end
end

local function band(a, b)
  local r, p = 0, 1
  for _ = 1, 8 do
    local x, y = a % 16, b % 16
    r = r + ANDT[x][y] * p
    a, b, p = (a - x) / 16, (b - y) / 16, p * 16
  end
  return r
end

local function bor(a, b)
  local r, p = 0, 1
  for _ = 1, 8 do
    local x, y = a % 16, b % 16
    r = r + ORT[x][y] * p
    a, b, p = (a - x) / 16, (b - y) / 16, p * 16
  end
  return r
end

local function bxor(a, b)
  local r, p = 0, 1
  for _ = 1, 8 do
    local x, y = a % 16, b % 16
    r = r + XORT[x][y] * p
    a, b, p = (a - x) / 16, (b - y) / 16, p * 16
  end
  return r
end

local function bnot(a)
  return 4294967295 - a
end

local function add(a, b) -- mod 2^32 加法
  return (a + b) % 4294967296
end

local function shl(a, n) -- 逻辑左移
  if n >= 32 then return 0 end
  return (a * 2 ^ n) % 4294967296
end

local function shr(a, n) -- 逻辑右移
  if n >= 32 then return 0 end
  return floor(a / 2 ^ n)
end

local function rotl(a, n)
  return bor(shl(a, n), shr(a, 32 - n))
end

local function tohex(n, len)
  return string.format("%0" .. (len or 8) .. "x", n)
end

M._bits = { band = band, bor = bor, bxor = bxor, bnot = bnot, shl = shl, shr = shr }

-- ===========================================================================
-- 2. MD5（RFC 1321）
-- ===========================================================================
local MD5_K, MD5_S = {}, {
  7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
  5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
  4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
  6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
}
do
  for i = 0, 63 do
    MD5_K[i] = floor(math.abs(math.sin(i + 1)) * 4294967296)
  end
end

local function md5_pad(msg)
  local len = #msg
  local bits = len * 8
  local pad = 64 - ((len + 9) % 64)
  if pad == 64 then pad = 0 end
  local tail = {}
  -- 64 位小端长度（低 32 位足够覆盖 < 512MB）
  local lo = bits % 4294967296
  local hi = floor(bits / 4294967296)
  for i = 0, 3 do
    tail[#tail + 1] = string.char(floor(lo / 2 ^ (8 * i)) % 256)
  end
  for i = 0, 3 do
    tail[#tail + 1] = string.char(floor(hi / 2 ^ (8 * i)) % 256)
  end
  return msg .. "\128" .. string.rep("\0", pad) .. table.concat(tail)
end

local function md5_digest(data)
  local msg = md5_pad(data)
  local a0, b0, c0, d0 = 0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476
  local words = {}
  for i = 1, #msg, 64 do
    for j = 0, 15 do
      local o = i + j * 4
      local b1, b2, b3, b4 = msg:byte(o, o + 3)
      words[j] = b1 + b2 * 256 + b3 * 65536 + b4 * 16777216
    end
    local A, B, C, D = a0, b0, c0, d0
    for i2 = 0, 63 do
      local f, g
      if i2 < 16 then
        f = bor(band(B, C), band(bnot(B), D))
        g = i2
      elseif i2 < 32 then
        f = bor(band(D, B), band(bnot(D), C))
        g = (5 * i2 + 1) % 16
      elseif i2 < 48 then
        f = bxor(bxor(B, C), D)
        g = (3 * i2 + 5) % 16
      else
        f = bxor(C, bor(B, bnot(D)))
        g = (7 * i2) % 16
      end
      local tmp = D
      D = C
      C = B
      local sum = add(add(add(A, f), MD5_K[i2]), words[g])
      B = add(B, rotl(sum, MD5_S[i2 + 1]))
      A = tmp
    end
    a0 = add(a0, A)
    b0 = add(b0, B)
    c0 = add(c0, C)
    d0 = add(d0, D)
  end
  local out = {}
  for _, v in ipairs({ a0, b0, c0, d0 }) do
    for i = 0, 3 do
      out[#out + 1] = string.char(floor(v / 2 ^ (8 * i)) % 256)
    end
  end
  return table.concat(out)
end

local function bytes2hex(s)
  return (s:gsub(".", function(c) return string.format("%02x", c:byte()) end))
end

function M.md5_bytes(s) return md5_digest(s) end
function M.md5_hex(s) return bytes2hex(md5_digest(s)) end

-- ===========================================================================
-- 3. SHA1（RFC 3174）
-- ===========================================================================
local function sha1_digest(data)
  local msg = data
  local len = #msg
  msg = msg .. "\128"
  local pad = (56 - (#msg % 64)) % 64
  msg = msg .. string.rep("\0", pad)
  local bits = len * 8
  -- SHA1 的长度域是 64 位 **大端**（MD5 是小端，别抄错）
  for i = 7, 0, -1 do
    msg = msg .. string.char(floor(bits / 2 ^ (8 * i)) % 256)
  end

  local h0, h1, h2, h3, h4 = 0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0
  local w = {}
  for i = 1, #msg, 64 do
    for j = 0, 15 do
      local o = i + j * 4
      local b1, b2, b3, b4 = msg:byte(o, o + 3)
      w[j] = b1 * 16777216 + b2 * 65536 + b3 * 256 + b4
    end
    for j = 16, 79 do
      w[j] = rotl(bxor(bxor(w[j - 3], w[j - 8]), bxor(w[j - 14], w[j - 16])), 1)
    end
    local a, b, c, d, e = h0, h1, h2, h3, h4
    for j = 0, 79 do
      local f, k
      if j < 20 then
        f = bor(band(b, c), band(bnot(b), d))
        k = 0x5A827999
      elseif j < 40 then
        f = bxor(bxor(b, c), d)
        k = 0x6ED9EBA1
      elseif j < 60 then
        f = bor(bor(band(b, c), band(b, d)), band(c, d))
        k = 0x8F1BBCDC
      else
        f = bxor(bxor(b, c), d)
        k = 0xCA62C1D6
      end
      local temp = add(add(add(add(rotl(a, 5), f), e), k), w[j])
      e = d
      d = c
      c = rotl(b, 30)
      b = a
      a = temp
    end
    h0 = add(h0, a)
    h1 = add(h1, b)
    h2 = add(h2, c)
    h3 = add(h3, d)
    h4 = add(h4, e)
  end
  return tohex(h0) .. tohex(h1) .. tohex(h2) .. tohex(h3) .. tohex(h4)
end

function M.sha1_hex(s) return sha1_digest(s) end

-- ===========================================================================
-- 4. HMAC-MD5（challenge 为 key，密码为消息，与 CryptoJS.HmacMD5 一致）
-- ===========================================================================
function M.hmac_md5_hex(key, msg)
  local bs = 64
  if #key > bs then key = md5_digest(key) end
  key = key .. string.rep("\0", bs - #key)
  local ipad, opad = {}, {}
  for i = 1, bs do
    local k = key:byte(i)
    ipad[i] = string.char(bxor(k, 0x36))
    opad[i] = string.char(bxor(k, 0x5c))
  end
  local inner = md5_digest(table.concat(ipad) .. msg)
  return bytes2hex(md5_digest(table.concat(opad) .. inner))
end

--- 兼容部分深澜固件的 md5(password + token)
function M.md5_concat_hex(msg, key)
  return M.md5_hex(msg .. key)
end

-- ===========================================================================
-- 5. UTF-8 -> UTF-16 code unit（JS charCodeAt 语义），再打包成 32bit 小端字
-- ===========================================================================
local function utf8_units(s)
  local units = {}
  local i, n = 1, #s
  while i <= n do
    local c = s:byte(i)
    local cp
    if c < 0x80 then
      cp = c
      i = i + 1
    elseif c < 0xE0 then
      cp = (c - 0xC0) * 64 + (s:byte(i + 1) or 0x80) - 0x80
      i = i + 2
    elseif c < 0xF0 then
      cp = (c - 0xE0) * 4096 + ((s:byte(i + 1) or 0x80) - 0x80) * 64 + ((s:byte(i + 2) or 0x80) - 0x80)
      i = i + 3
    else
      cp = (c - 0xF0) * 262144 + ((s:byte(i + 1) or 0x80) - 0x80) * 4096
        + ((s:byte(i + 2) or 0x80) - 0x80) * 64 + ((s:byte(i + 3) or 0x80) - 0x80)
      i = i + 4
    end
    if cp >= 0x10000 then
      local v = cp - 0x10000
      units[#units + 1] = 0xD800 + floor(v / 1024)
      units[#units + 1] = 0xDC00 + (v % 1024)
    else
      units[#units + 1] = cp
    end
  end
  return units
end

-- 注意：JS 的 `s()` 用按位 OR 拼装，不是加法（charCode > 255 时两者结果不同）。
local function str2ints(s, include_len)
  local u = utf8_units(s)
  local v = {}
  for i = 1, #u, 4 do
    v[#v + 1] = bor(bor(bor(u[i] or 0, shl(u[i + 1] or 0, 8)),
                       shl(u[i + 2] or 0, 16)), shl(u[i + 3] or 0, 24))
  end
  if include_len then v[#v + 1] = #u end
  return v
end

-- ===========================================================================
-- 6. XXTEA（深澜 xEncode）
-- ===========================================================================
function M.xencode(data, key)
  if data == "" then return "" end
  local v = str2ints(data, true)
  local k = str2ints(key, false)
  while #k < 4 do k[#k + 1] = 0 end

  local n = #v - 1
  local z, y = v[n + 1], v[1]
  local d = 0
  local C = 0x9E3779B9
  local q = 6 + floor(52 / (n + 1))

  while q > 0 do
    q = q - 1
    d = add(d, C)
    local e = shr(d, 2) % 4
    for p = 0, n - 1 do
      y = v[p + 2]
      local m = bxor(shr(z, 5), shl(y, 2))
      m = add(m, bxor(bxor(shr(y, 3), shl(z, 4)), bxor(d, y)))
      m = add(m, bxor(k[bxor(p % 4, e) + 1] or 0, z))
      z = add(v[p + 1], m)
      v[p + 1] = z
    end
    y = v[1]
    local m = bxor(shr(z, 5), shl(y, 2))
    m = add(m, bxor(bxor(shr(y, 3), shl(z, 4)), bxor(d, y)))
    m = add(m, bxor(k[bxor(n % 4, e) + 1] or 0, z))
    z = add(v[n + 1], m)
    v[n + 1] = z
  end

  local out = {}
  for i = 1, #v do
    local x = v[i]
    out[i] = string.char(x % 256, floor(x / 256) % 256, floor(x / 65536) % 256, floor(x / 16777216) % 256)
  end
  return table.concat(out)
end

-- ===========================================================================
-- 7. base64
-- ===========================================================================
local STD_ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
local SRUN_ALPHA = "LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA"

function M.b64(data, alpha)
  alpha = alpha or STD_ALPHA
  local out, len = {}, #data
  local i = 1
  while i <= len do
    local b1 = data:byte(i) or 0
    local b2 = data:byte(i + 1)
    local b3 = data:byte(i + 2)
    local n = b1 * 65536 + (b2 or 0) * 256 + (b3 or 0)
    local c1 = floor(n / 262144) % 64
    local c2 = floor(n / 4096) % 64
    local c3 = floor(n / 64) % 64
    local c4 = n % 64
    out[#out + 1] = alpha:sub(c1 + 1, c1 + 1)
    out[#out + 1] = alpha:sub(c2 + 1, c2 + 1)
    out[#out + 1] = b2 and alpha:sub(c3 + 1, c3 + 1) or "="
    out[#out + 1] = b3 and alpha:sub(c4 + 1, c4 + 1) or "="
    i = i + 3
  end
  return table.concat(out)
end

function M.b64_std(data) return M.b64(data, STD_ALPHA) end
function M.srun_b64(data) return M.b64(data, SRUN_ALPHA) end

-- ===========================================================================
-- 8. 深澜参数拼装
-- ===========================================================================
local ENC_VER = "srun_bx1"

local function json_escape(s)
  s = s:gsub('[%z\1-\31\\"]', function(c)
    if c == '"' then return '\\"' end
    if c == "\\" then return "\\\\" end
    if c == "\n" then return "\\n" end
    if c == "\r" then return "\\r" end
    if c == "\t" then return "\\t" end
    return string.format("\\u%04x", c:byte())
  end)
  return s
end

function M.json_escape(s) return (json_escape(s)) end

--- {\"username\":\"...\",\"password\":\"...\",\"ip\":\"...\",\"acid\":\"..\",\"enc_ver\":\"srun_bx1\"}
function M.build_info_str(username, password, ip, acid)
  return '{"username":"' .. json_escape(username) .. '","password":"' .. json_escape(password)
    .. '","ip":"' .. json_escape(ip) .. '","acid":"' .. json_escape(acid)
    .. '","enc_ver":"' .. ENC_VER .. '"}'
end

function M.build_info(username, password, ip, acid, token)
  local js = M.build_info_str(username, password, ip, acid)
  return "{SRBX1}" .. M.srun_b64(M.xencode(js, token))
end

function M.build_chksum(token, username, hmd5, ac_id, ip, n, type_, info)
  local raw = token .. username .. token .. hmd5 .. token .. ac_id .. token .. ip
    .. token .. n .. token .. type_ .. token .. info
  return M.sha1_hex(raw)
end

--- 自助服务 SSO：base64("zh-CN:<user>:<md5(password)>")
function M.sso_data(username, password)
  return M.b64_std("zh-CN:" .. username .. ":" .. M.md5_hex(password))
end

return M
