--[[
  jlau-srun / net.lua
  多网卡发现：列出带 IPv4 地址的可用上行接口（名称 + IP）。

  优先级：
    1. OpenWrt ubus：network.interface dump（有 ubus 时最准）
    2. `ip -4 -o addr show`（iproute2 / busybox）
    3. `ifconfig -a`（兜底）

  过滤回环、链路本地、隧道与虚拟网桥；同接口多地址只取第一个。
]]

local json = require("jlau-srun.json")

local M = {}

local VIRTUAL_PREFIXES = {
  "lo", "docker", "veth", "virbr", "vmnet", "vboxnet", "tun", "tap", "utun",
  "awdl", "llw", "anpi", "gif", "stf", "bridge", "vmenet", "pktap", "ap",
  "nan", "tailscale", "zt", "wg", "dummy", "cni", "flannel", "kube", "podman",
}

function M.is_virtual_name(name)
  name = tostring(name or "")
  if name == "br0" or name:sub(1, 3) == "br-" or name:sub(1, 4) == "br0." then
    return true
  end
  for _, p in ipairs(VIRTUAL_PREFIXES) do
    if name:sub(1, #p) == p then return true end
  end
  return false
end

function M.is_usable_ip(ip)
  ip = tostring(ip or "")
  local a, b = ip:match("^(%d+)%.(%d+)%.")
  if not a then return false end
  a, b = tonumber(a), tonumber(b)
  if not a or not b then return false end
  if a == 127 or a == 0 or a >= 224 then return false end
  if a == 169 and b == 254 then return false end
  return true
end

local function add_unique(list, seen, name, ip)
  name, ip = tostring(name or ""), tostring(ip or "")
  if name == "" or ip == "" then return end
  if seen[name] then return end
  if not M.is_usable_ip(ip) or M.is_virtual_name(name) then return end
  seen[name] = true
  list[#list + 1] = { name = name, ip = ip }
end

local function from_ubus()
  local p = io.popen("ubus call network.interface dump 2>/dev/null")
  if not p then return {} end
  local text = p:read("*a") or ""
  p:close()
  if text == "" then return {} end
  local root = json.decode_safe(text)
  if type(root) ~= "table" or type(root.interface) ~= "table" then return {} end
  local out, seen = {}, {}
  for _, iface in ipairs(root.interface) do
    if type(iface) == "table" and iface.up ~= false then
      local dev = iface.l3_device
      if not dev or dev == "" then dev = iface.device end
      local addrs = iface["ipv4-address"]
      if type(addrs) == "table" then
        for _, a in ipairs(addrs) do
          local ip = type(a) == "table" and (a.address or "") or ""
          if ip ~= "" then
            add_unique(out, seen, dev, ip)
            break
          end
        end
      end
    end
  end
  return out
end

local function from_ip_cmd()
  local p = io.popen("ip -4 -o addr show 2>/dev/null")
  if not p then return {} end
  local text = p:read("*a") or ""
  p:close()
  local out, seen = {}, {}
  for line in text:gmatch("[^\r\n]+") do
    local name, rest = line:match("^%s*%d+:%s*([^%s:@]+)@?[^:]*:%s+(.*)$")
    if name then
      local ip = rest:match("inet%s+([%d%.]+)/")
      if ip then add_unique(out, seen, name, ip) end
    end
  end
  return out
end

local function from_ifconfig()
  local p = io.popen("ifconfig -a 2>/dev/null")
  if not p then return {} end
  local text = p:read("*a") or ""
  p:close()
  local out, seen = {}, {}
  local cur = nil
  for line in text:gmatch("[^\r\n]+") do
    if line:match("^%S") then
      cur = line:match("^([^%s:]+)")
    elseif cur then
      local ip = line:match("inet%s+addr:(%d+%.%d+%.%d+%.%d+)")
        or line:match("inet%s+(%d+%.%d+%.%d+%.%d+)")
      if ip then add_unique(out, seen, cur, ip) end
    end
  end
  return out
end

--- 列出可用网卡（按名称稳定排序）
function M.list()
  local list = from_ubus()
  if #list == 0 then list = from_ip_cmd() end
  if #list == 0 then list = from_ifconfig() end
  table.sort(list, function(a, b) return a.name < b.name end)
  return list
end

--- 该门户是否指向本机回环（自测 / 本地 mock）
function M.portal_is_loopback(portal)
  local host = tostring(portal or ""):match("^https?://([^/:]+)") or ""
  host = host:lower()
  return host == "localhost" or host == "::1" or host == "0.0.0.0"
    or host:sub(1, 4) == "127."
end

return M
