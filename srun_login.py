#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
吉林农业大学校园网 · 深澜 SRun 认证客户端 (零依赖 / 可部署)
=============================================================
门户: http://202.198.1.80
服务: SRunCGIAuthIntfSvr V1.18 B20191227   (Srun portal golang)

接口（逆向自门户 /static/js/jquery.srun.portal.js + all.min.js）:
    GET /cgi-bin/get_challenge?username=&ip=&callback=cb   -> token / client_ip
    GET /cgi-bin/srun_portal?action=login&...&callback=cb  -> 认证结果
    GET /cgi-bin/srun_portal?action=logout&ac_id=&ip=&callback=cb
    GET /cgi-bin/rad_user_info?callback=cb                 -> 在线会话/流量/余额

加密链路（逐字节与浏览器一致，已用 node 加载门户 JS 交叉验证）:
    token  = challenge
    hmd5   = HMAC-MD5(key=token, msg=password)          # js-md5 的 md5(pwd, token)
    info   = "{SRBX1}" + srun_b64( xEncode(JSON, token) )
             xEncode = XXTEA(delta=0x9E3779B9, 32bit)
             srun_b64 字母表 LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA
    chksum = SHA1( token+username + token+hmd5 + token+ac_id + token+ip
                   + token+200 + token+1 + token+info )
    password 字段 = "{MD5}" + hmd5

用法:
    python3 srun_login.py probe                 # 探测门户/本机 IP/在线状态
    python3 srun_login.py login -u 学号 -p 密码
    python3 srun_login.py status                # 在线信息 + 外网连通
    python3 srun_login.py daemon                # 断网自动重连（读 config.json）
    python3 srun_login.py logout                # 下线当前 IP
"""

from __future__ import annotations

import argparse
import base64
import getpass
import hashlib
import hmac
import json
import logging
import os
import random
import re
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional, Tuple

# ----------------------------------------------------------------------------
# 常量
# ----------------------------------------------------------------------------
DEFAULT_PORTAL = "http://202.198.1.80"
DEFAULT_AC_ID = "4"
CGI = "/cgi-bin"

SRUN_BASE64_ALPHA = "LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA"
STD_BASE64_ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
_B64_TRANS = str.maketrans(STD_BASE64_ALPHA, SRUN_BASE64_ALPHA)

ENC_VER = "srun_bx1"
N_PARAM = "200"
TYPE_PARAM = "1"

DEFAULT_UA = (
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"
)

CONFIG_NAME = "config.json"
LOG_NAME = "srun.log"

ECODE_MSG = {
    0: "成功",
    1: "账号或密码错误",
    2: "账号已欠费",
    3: "账号已停机",
    4: "账号被禁用",
    5: "密码错误次数过多",
    6: "账号已在线",
    7: "AC 认证失败",
    8: "系统繁忙",
    9: "IP 不在允许范围",
    10: "MAC 地址不匹配",
    11: "账号不在线",
    12: "参数错误",
    13: "不在认证时间段",
    14: "流量/时长超限",
}

ERROR_MSG = {
    "ok": "成功",
    "": "成功",
    "login_error": "登录失败",
    "logout_error": "下线失败",
    "password_error": "账号或密码错误",
    "chksum_error": "校验和错误（加密链路不匹配）",
    "sign_error": "签名校验失败（chksum 不匹配）",
    "info_error": "info 解密失败（XXTEA/base64 不匹配）",
    "ip_already_online_error": "该 IP 已在线",
    "not_online_error": "该 IP 当前不在线",
    "user_not_found": "用户不存在",
    "no_response_data_error": "AC/Radius 无响应（常见于该 IP 已在线，或需在校园网内发起）",
    "E2901": "账号或密码错误",
    "E2902": "账号已欠费",
    "E2903": "账号已停机",
    "E2904": "账号被禁用",
    "E2606": "IP 已被其他账号绑定",
    "E2610": "在线设备数超限",
    "E2553": "密码错误次数过多，账号被锁定",
}

SUCCESS_ERRORS = ("ok", "")
ALREADY_ONLINE = ("ip_already_online_error", "already_online", "E2620")

log = logging.getLogger("srun")


# ----------------------------------------------------------------------------
# 加密原语
# ----------------------------------------------------------------------------
def _str2ints(s: str, include_len: bool) -> List[int]:
    """JS s(a,b)：每 4 个 charCode 组成 32bit 小端 int（精确复刻 charCodeAt）。"""
    codes = [ord(c) for c in s]
    v = []
    for i in range(0, len(codes), 4):
        chunk = codes[i:i + 4] + [0] * (4 - len(codes[i:i + 4]))
        v.append((chunk[0] | chunk[1] << 8 | chunk[2] << 16 | chunk[3] << 24) & 0xFFFFFFFF)
    if include_len:
        v.append(len(codes))
    return v


def _ints2bytes(v: List[int]) -> bytes:
    return b"".join(struct.pack("<I", x & 0xFFFFFFFF) for x in v)


def xencode(data: str, key: str) -> bytes:
    """深澜 xEncode = XXTEA（32 位无符号，delta=0x9E3779B9）。"""
    if data == "":
        return b""
    v = _str2ints(data, True)
    k = _str2ints(key, False)
    while len(k) < 4:
        k.append(0)

    n = len(v) - 1
    z, y, d = v[n], v[0], 0
    c = 0x9E3779B9
    q = 6 + 52 // (n + 1)

    while q > 0:
        q -= 1
        d = (d + c) & 0xFFFFFFFF
        e = (d >> 2) & 3
        for p in range(n):
            y = v[p + 1]
            m = ((z >> 5) ^ ((y << 2) & 0xFFFFFFFF)) & 0xFFFFFFFF
            m = (m + ((((y >> 3) ^ ((z << 4) & 0xFFFFFFFF)) ^ (d ^ y)) & 0xFFFFFFFF)) & 0xFFFFFFFF
            m = (m + ((k[(p & 3) ^ e] ^ z) & 0xFFFFFFFF)) & 0xFFFFFFFF
            z = (v[p] + m) & 0xFFFFFFFF
            v[p] = z
        y = v[0]
        m = ((z >> 5) ^ ((y << 2) & 0xFFFFFFFF)) & 0xFFFFFFFF
        m = (m + ((((y >> 3) ^ ((z << 4) & 0xFFFFFFFF)) ^ (d ^ y)) & 0xFFFFFFFF)) & 0xFFFFFFFF
        m = (m + ((k[(n & 3) ^ e] ^ z) & 0xFFFFFFFF)) & 0xFFFFFFFF
        z = (v[n] + m) & 0xFFFFFFFF
        v[n] = z

    return _ints2bytes(v)


def srun_base64(data: bytes) -> str:
    """深澜自定义字母表 base64（仅换表，填充符仍为 =）。"""
    return base64.b64encode(data).decode("ascii").translate(_B64_TRANS)


def build_info(username: str, password: str, ip: str, acid: str, token: str) -> str:
    payload = {
        "username": username,
        "password": password,
        "ip": ip,
        "acid": acid,
        "enc_ver": ENC_VER,
    }
    js = json.dumps(payload, separators=(",", ":"), ensure_ascii=False)
    return "{SRBX1}" + srun_base64(xencode(js, token))


def hmd5_password(password: str, token: str) -> str:
    """js-md5 的 md5(password, token) —— 实测为 HMAC-MD5(key=token, msg=password)。"""
    return hmac.new(token.encode("utf-8"), password.encode("utf-8"), hashlib.md5).hexdigest()


def hmd5_concat(password: str, token: str) -> str:
    """兼容部分深澜版本的 md5(password + token)。"""
    return hashlib.md5((password + token).encode("utf-8")).hexdigest()


def build_chksum(token: str, username: str, hmd5: str, ac_id: str, ip: str,
                 n: str, type_: str, info: str) -> str:
    raw = (token + username + token + hmd5 + token + ac_id + token + ip +
           token + n + token + type_ + token + info)
    return hashlib.sha1(raw.encode("utf-8")).hexdigest()


def parse_jsonp(text: str) -> Dict[str, Any]:
    """解析 cb({...}) 形式的 JSONP。"""
    text = text.strip()
    start, end = text.find("{"), text.rfind("}")
    if start == -1 or end < start:
        raise ValueError(f"无法解析响应: {text[:200]!r}")
    return json.loads(text[start:end + 1])


# ----------------------------------------------------------------------------
# 结果对象
# ----------------------------------------------------------------------------
@dataclass
class LoginResult:
    ok: bool
    error: str = ""
    ecode: Any = None
    message: str = ""
    raw: Dict[str, Any] = field(default_factory=dict)
    ip: str = ""
    elapsed: float = 0.0
    note: str = ""

    def __str__(self) -> str:
        head = "✅ 登录成功" if self.ok else "❌ 登录失败"
        detail = self.message or ERROR_MSG.get(self.error, self.error)
        extra = f" {self.note}" if self.note else ""
        return f"{head}（{self.elapsed:.2f}s）ip={self.ip or '-'} error={self.error!r} {detail}{extra}"


# ----------------------------------------------------------------------------
# 客户端
# ----------------------------------------------------------------------------
class SrunClient:
    def __init__(self, portal: str = DEFAULT_PORTAL, ac_id: str = DEFAULT_AC_ID,
                 timeout: float = 12.0, ua: str = DEFAULT_UA, insecure_tls: bool = True,
                 iface: Optional["NetInterface"] = None):
        self.portal = portal.rstrip("/")
        self.ac_id = str(ac_id)
        self.timeout = timeout
        self.ua = ua
        self.iface = iface
        self._ssl_ctx = None
        if self.portal.startswith("https") and insecure_tls:
            import ssl
            ctx = ssl.create_default_context()
            ctx.check_hostname = False
            ctx.verify_mode = ssl.CERT_NONE
            self._ssl_ctx = ctx

    def for_interface(self, iface: Optional["NetInterface"]) -> "SrunClient":
        """派生绑定到指定网卡的客户端（None 表示走默认路由）。"""
        return SrunClient(self.portal, self.ac_id, self.timeout, self.ua,
                          insecure_tls=self._ssl_ctx is not None, iface=iface)

    # ---------------- HTTP ----------------
    def _get(self, path: str, params: Optional[Dict[str, Any]] = None,
             callback: Optional[str] = "cb") -> str:
        url = self.portal + path
        if params is not None:
            q = dict(params)
            if callback:
                q["callback"] = callback
            url += "?" + urllib.parse.urlencode(q)
        log.debug("GET %s", url)
        if self.iface is not None:
            status, body = http_get_bound(url, self.iface, self.timeout, headers={
                "User-Agent": self.ua,
                "Accept": "*/*",
                "Accept-Language": "zh-CN,zh;q=0.9",
            })
            if status >= 400:
                raise RuntimeError(f"HTTP {status} {path}: {body[:200]}")
            return body
        req = urllib.request.Request(url, headers={
            "User-Agent": self.ua,
            "Accept": "*/*",
            "Accept-Language": "zh-CN,zh;q=0.9",
        })
        try:
            with urllib.request.urlopen(req, timeout=self.timeout, context=self._ssl_ctx) as r:
                return r.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            body = e.read().decode("utf-8", "replace")
            raise RuntimeError(f"HTTP {e.code} {path}: {body[:200]}") from None
        except urllib.error.URLError as e:
            raise RuntimeError(f"无法连接门户 {self.portal}{path}: {e.reason}") from None

    # ---------------- 接口 ----------------
    def get_challenge(self, username: str = "", ip: str = "") -> Dict[str, Any]:
        return parse_jsonp(self._get(f"{CGI}/get_challenge", {"username": username, "ip": ip}))

    def online_info(self) -> Dict[str, Any]:
        try:
            return parse_jsonp(self._get(f"{CGI}/rad_user_info", {}))
        except Exception:
            return {}

    def is_online(self) -> bool:
        info = self.online_info()
        return info.get("error") == "ok" and bool(info.get("online_ip"))

    def portal_ac_id(self) -> str:
        body = self._get("/srun_portal_pc", {"theme": "wifi"}, callback=None)
        m = re.search(r'id="ac_id"\s+value="(\d+)"', body) or re.search(r"ac_id=(\d+)", body)
        return m.group(1) if m else self.ac_id

    def login(self, username: str, password: str, ip: str = "",
              hmd5_mode: str = "hmac", os_name: str = "Windows 10",
              name: str = "Windows", double_stack: int = 0,
              retries: int = 2, trust_online: bool = True) -> LoginResult:
        t0 = time.time()
        last: Optional[LoginResult] = None
        for attempt in range(retries + 1):
            try:
                ch = self.get_challenge(username, ip)
            except Exception as e:
                last = LoginResult(False, error="network", message=str(e), elapsed=time.time() - t0)
                time.sleep(1.0 + attempt)
                continue

            if ch.get("error") not in SUCCESS_ERRORS and ch.get("res") != "ok":
                msg = str(ch.get("error_msg") or ch.get("error") or "")
                return LoginResult(False, error=ch.get("error", ""), ecode=ch.get("ecode"),
                                   message=ERROR_MSG.get(msg, msg) or msg, raw=ch,
                                   elapsed=time.time() - t0)

            token = ch.get("challenge", "")
            client_ip = ip or ch.get("client_ip") or ch.get("online_ip") or ""
            if not token or not client_ip:
                last = LoginResult(False, error="challenge",
                                   message=f"challenge 响应异常: {ch}", raw=ch,
                                   elapsed=time.time() - t0)
                time.sleep(1.0 + attempt)
                continue

            hmd5 = (hmd5_password if hmd5_mode == "hmac" else hmd5_concat)(password, token)
            info = build_info(username, password, client_ip, self.ac_id, token)
            params = {
                "action": "login",
                "username": username,
                "password": "{MD5}" + hmd5,
                "ac_id": self.ac_id,
                "ip": client_ip,
                "chksum": build_chksum(token, username, hmd5, self.ac_id, client_ip,
                                       N_PARAM, TYPE_PARAM, info),
                "info": info,
                "n": N_PARAM,
                "type": TYPE_PARAM,
                "os": os_name,
                "name": name,
                "double_stack": double_stack,
            }
            try:
                resp = parse_jsonp(self._get(f"{CGI}/srun_portal", params))
            except Exception as e:
                last = LoginResult(False, error="network", message=str(e), ip=client_ip,
                                   elapsed=time.time() - t0)
                time.sleep(1.0 + attempt)
                continue

            err = str(resp.get("error", "")).strip()
            suc = str(resp.get("suc_msg", "")).strip()
            ploy = str(resp.get("ploy_msg", "")).strip()
            errmsg = str(resp.get("error_msg", "")).strip()
            elapsed = time.time() - t0

            if err in SUCCESS_ERRORS:
                if suc in ALREADY_ONLINE or "already" in suc.lower():
                    return LoginResult(True, error=suc or "already_online",
                                       message="该 IP 已在线，无需重复登录", raw=resp,
                                       ip=client_ip, elapsed=elapsed)
                msg = ploy if ploy and not ploy.startswith("E0000") else "登录成功"
                return LoginResult(True, error=err or "ok", ecode=resp.get("ecode"),
                                   message=msg, raw=resp, ip=client_ip, elapsed=elapsed)

            human = (ERROR_MSG.get(errmsg) or ERROR_MSG.get(err) or
                     ECODE_MSG.get(resp.get("ecode") if isinstance(resp.get("ecode"), int) else -1) or
                     ploy or errmsg or err)

            # 已在线场景：no_response_data_error / 直接查会话
            if trust_online and (errmsg == "no_response_data_error" or err == "login_error"):
                info_now = self.online_info()
                if info_now.get("error") == "ok" and info_now.get("online_ip") == client_ip:
                    return LoginResult(True, error=err, message="该 IP 已有在线会话",
                                       raw=resp, ip=client_ip, elapsed=elapsed,
                                       note=f"(账号 {info_now.get('user_name')})")

            retryable = err in ("sign_error", "chksum_error", "info_error") and attempt < retries
            last = LoginResult(False, error=err, ecode=resp.get("ecode"), message=human,
                               raw=resp, ip=client_ip, elapsed=elapsed)
            if retryable:
                if hmd5_mode == "hmac":
                    hmd5_mode = "concat"
                time.sleep(1.5 + attempt)
                continue
            return last

        return last or LoginResult(False, error="unknown", message="登录未完成",
                                   elapsed=time.time() - t0)

    def logout(self, username: str = "", ip: str = "") -> Dict[str, Any]:
        params = {"action": "logout", "ac_id": self.ac_id, "ip": ip}
        if username:
            params["username"] = username
        return parse_jsonp(self._get(f"{CGI}/srun_portal", params))


# ----------------------------------------------------------------------------
# 工具函数
# ----------------------------------------------------------------------------
def setup_logging(verbose: bool, logfile: Optional[str]) -> None:
    handlers: List[logging.Handler] = [logging.StreamHandler(sys.stdout)]
    if logfile:
        handlers.append(logging.FileHandler(logfile, encoding="utf-8"))
    logging.basicConfig(level=logging.DEBUG if verbose else logging.INFO,
                        format="%(asctime)s %(levelname)s %(message)s",
                        handlers=handlers, force=True)


def load_config(path: str) -> Dict[str, Any]:
    for p in (path, os.path.join(os.path.dirname(os.path.abspath(__file__)), CONFIG_NAME)):
        if p and os.path.exists(p):
            with open(p, "r", encoding="utf-8") as f:
                cfg = json.load(f)
            cfg["_path"] = p
            return cfg
    return {}


def read_keychain(service: str, account: str = "") -> str:
    """macOS: security find-generic-password -s SERVICE [-a ACCOUNT] -w"""
    cmd = ["security", "find-generic-password", "-s", service, "-w"]
    if account:
        cmd[3:3] = ["-a", account]
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=5).stdout.strip()
    except Exception:
        return ""


def resolve_password(value: str, cfg: Dict[str, Any]) -> str:
    if not value:
        value = str(cfg.get("password", "") or "")
    if value.startswith("keychain:"):
        svc = value.split(":", 1)[1]
        return read_keychain(svc, str(cfg.get("user", "")))
    if value == "-" or value == "stdin":
        return getpass.getpass("校园网密码: ")
    return value


# ----------------------------------------------------------------------------
# 多网卡发现与绑定
# ----------------------------------------------------------------------------
@dataclass
class NetInterface:
    name: str
    ip: str


_VIRTUAL_PREFIXES = (
    "lo", "docker", "veth", "virbr", "vmnet", "vboxnet", "tun", "tap", "utun",
    "awdl", "llw", "anpi", "gif", "stf", "bridge", "vmenet", "pktap", "ap",
    "nan", "tailscale", "zt", "wg", "dummy", "cni", "flannel", "kube", "podman",
)


def is_virtual_name(name: str) -> bool:
    if name == "br0" or name.startswith("br-") or name.startswith("br0."):
        return True
    return any(name.startswith(p) for p in _VIRTUAL_PREFIXES)


def is_usable_ip(ip: str) -> bool:
    try:
        addr = socket.inet_aton(ip)
    except OSError:
        return False
    first, second = addr[0], addr[1]
    return not (first == 127 or first == 0 or first >= 224 or (first == 169 and second == 254))


def _parse_ifconfig(text: str) -> List[NetInterface]:
    """解析 macOS / Linux / BusyBox 的 ifconfig 输出。"""
    out: List[NetInterface] = []
    name = ""
    for line in text.splitlines():
        if line and not line[0].isspace():
            m = re.match(r"^([^:\s]+)", line)
            name = m.group(1) if m else ""
            continue
        if not name:
            continue
        m = re.search(r"\binet (?:addr:)?(\d+\.\d+\.\d+\.\d+)", line)
        if m:
            out.append(NetInterface(name=name, ip=m.group(1)))
    return out


def _parse_ip_addr_o(text: str) -> List[NetInterface]:
    out: List[NetInterface] = []
    for line in text.splitlines():
        m = re.match(r"^\d+:\s+([^:@\s]+)(?:@\S+)?:\s+.*\binet\s+(\d+\.\d+\.\d+\.\d+)/", line)
        if m:
            out.append(NetInterface(name=m.group(1), ip=m.group(2)))
    return out


def list_interfaces() -> List[NetInterface]:
    """列出可用于登录的非回环 IPv4 网卡（过滤隧道/虚拟网桥）。"""
    items: List[NetInterface] = []
    try:
        if sys.platform == "win32":
            script = ("Get-NetIPAddress -AddressFamily IPv4 | "
                      "Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | "
                      "ForEach-Object { \"$($_.InterfaceAlias)|$($_.IPAddress)\" }")
            proc = subprocess.run(
                ["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
                capture_output=True, text=True, timeout=10,
            )
            for line in proc.stdout.splitlines():
                if "|" in line:
                    name, ip = line.split("|", 1)
                    items.append(NetInterface(name.strip(), ip.strip()))
        else:
            if sys.platform.startswith("linux"):
                proc = subprocess.run(["ip", "-4", "-o", "addr", "show"],
                                      capture_output=True, text=True, timeout=5)
                if proc.returncode == 0:
                    items = _parse_ip_addr_o(proc.stdout)
            if not items:
                proc = subprocess.run(["ifconfig", "-a"], capture_output=True, text=True, timeout=5)
                items = _parse_ifconfig(proc.stdout)
    except Exception:
        items = []

    out: List[NetInterface] = []
    for it in items:
        if not it.name or not is_usable_ip(it.ip) or is_virtual_name(it.name):
            continue
        if any(x.name == it.name for x in out):
            continue
        out.append(it)
    return out


def portal_host(portal: str) -> str:
    try:
        return (urllib.parse.urlsplit(portal).hostname or "").lower()
    except Exception:
        return ""


def portal_is_loopback(portal: str) -> bool:
    host = portal_host(portal)
    return host in ("localhost", "::1", "0.0.0.0") or host.startswith("127.")


def default_local_ip(portal: str = DEFAULT_PORTAL) -> str:
    try:
        host = portal_host(portal) or "223.5.5.5"
        port = 443 if portal.startswith("https://") else 80
        infos = socket.getaddrinfo(host, port, socket.AF_INET, socket.SOCK_DGRAM)
        target = infos[0][4]
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(2)
        s.connect(target)
        ip = s.getsockname()[0]
        s.close()
        return ip
    except Exception:
        return ""


def local_ip_udp() -> str:
    return default_local_ip()


def order_interfaces(ifaces: List[NetInterface], preferred_ip: str) -> List[NetInterface]:
    return sorted(ifaces, key=lambda it: (it.ip != preferred_ip, it.name))


def targets_for(cfg: Dict[str, Any], only: str = "") -> List[Optional[NetInterface]]:
    """返回本轮要操作的网卡；回环门户/找不到网卡时退回默认路由单个目标。"""
    portal = str(cfg.get("portal", DEFAULT_PORTAL) or DEFAULT_PORTAL)
    if (portal_is_loopback(portal) or not portal.startswith("http://")) and not only:
        return [None]
    items = order_interfaces(list_interfaces(), default_local_ip(portal))
    if only:
        items = [it for it in items if only in (it.name, it.ip)]
    if not items and not only:
        return [None]
    return list(items)


def target_label(target: Optional[NetInterface]) -> str:
    return f"{target.name} · {target.ip}" if target else "默认路由"


def bind_to_device(sock: socket.socket, name: str) -> None:
    """把 socket 强制绑定到物理接口。"""
    try:
        if sys.platform.startswith("linux"):
            so_bindtodevice = getattr(socket, "SO_BINDTODEVICE", 25)
            sock.setsockopt(socket.SOL_SOCKET, so_bindtodevice, name.encode() + b"\x00")
        elif sys.platform == "darwin":
            index = socket.if_nametoindex(name)
            ip_bound_if = 25
            sock.setsockopt(socket.IPPROTO_IP, ip_bound_if, index)
    except (AttributeError, OSError):
        # 非 Linux/macOS（如 Windows）退化为只绑定源 IP
        pass


def _parse_http_response(raw: bytes) -> Tuple[int, str]:
    sep = b"\r\n\r\n"
    idx = raw.find(sep)
    sep_len = 4
    if idx < 0:
        sep, sep_len = b"\n\n", 2
        idx = raw.find(sep)
    if idx < 0:
        raise RuntimeError("HTTP 响应缺少头部")
    head = raw[:idx].decode("utf-8", "replace")
    lines = head.splitlines()
    status_line = lines[0] if lines else ""
    parts = status_line.split()
    if len(parts) < 2 or not parts[1].isdigit():
        raise RuntimeError(f"HTTP 状态行异常: {status_line}")
    status = int(parts[1])
    content_length: Optional[int] = None
    chunked = False
    for line in lines[1:]:
        if ":" not in line:
            continue
        k, v = line.split(":", 1)
        k, v = k.strip().lower(), v.strip()
        if k == "content-length":
            try:
                content_length = int(v)
            except ValueError:
                pass
        elif k == "transfer-encoding" and "chunked" in v.lower():
            chunked = True
    body = raw[idx + sep_len:]
    if chunked:
        out = bytearray()
        pos = 0
        while True:
            nl = body.find(b"\r\n", pos)
            if nl < 0:
                raise RuntimeError("chunked 响应不完整")
            size_s = body[pos:nl].split(b";", 1)[0].strip()
            try:
                size = int(size_s, 16)
            except ValueError:
                raise RuntimeError(f"chunked 块长度非法: {size_s!r}") from None
            pos = nl + 2
            if size == 0:
                break
            out += body[pos:pos + size]
            pos += size + 2
        body = bytes(out)
    elif content_length is not None:
        body = body[:content_length]
    return status, body.decode("utf-8", "replace")


def http_get_bound(url: str, iface: NetInterface, timeout: float = 12.0,
                   headers: Optional[Dict[str, str]] = None) -> Tuple[int, str]:
    """绑定指定网卡与源地址发起 HTTP/1.1 GET（仅支持 http://）。"""
    if not url.startswith("http://"):
        raise RuntimeError("多网卡绑定仅支持 http:// 地址")
    rest = url[len("http://"):]
    hostport, _, path = rest.partition("/")
    path = "/" + path if path or rest.endswith("/") else "/"
    host, _, port_s = hostport.rpartition(":")
    if not host:
        host, port = hostport, 80
    else:
        port = int(port_s) if port_s.isdigit() else 80
        if not port_s.isdigit():
            host, port = hostport, 80

    infos = socket.getaddrinfo(host, port, socket.AF_INET, socket.SOCK_STREAM)
    if not infos:
        raise RuntimeError(f"{host} 没有 IPv4 地址")
    remote = infos[0][4]
    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    try:
        bind_to_device(sock, iface.name)
        sock.bind((iface.ip, 0))
        sock.connect(remote)
        host_header = host if port == 80 else f"{host}:{port}"
        lines = [
            f"GET {path} HTTP/1.1",
            f"Host: {host_header}",
            "Accept: */*",
            "Connection: close",
        ]
        for k, v in (headers or {}).items():
            lines.append(f"{k}: {v}")
        lines.extend(["", ""])
        sock.sendall("\r\n".join(lines).encode("utf-8"))
        chunks: List[bytes] = []
        total = 0
        while True:
            try:
                data = sock.recv(8192)
            except socket.timeout:
                if not chunks:
                    raise RuntimeError("读取响应超时") from None
                break
            if not data:
                break
            chunks.append(data)
            total += len(data)
            if total > 4 * 1024 * 1024:
                raise RuntimeError("HTTP 响应超过 4MB")
            raw = b"".join(chunks)
            if b"\r\n\r\n" in raw or b"\n\n" in raw:
                sep = b"\r\n\r\n" if b"\r\n\r\n" in raw else b"\n\n"
                idx = raw.find(sep)
                head_low = raw[:idx].decode("latin1").lower()
                body_len = len(raw) - idx - len(sep)
                if "transfer-encoding: chunked" in head_low:
                    if raw.endswith(b"0\r\n\r\n"):
                        break
                elif "content-length:" in head_low:
                    try:
                        cl = int(head_low.split("content-length:", 1)[1].split("\r\n", 1)[0].split("\n", 1)[0].strip())
                        if body_len >= cl:
                            break
                    except ValueError:
                        pass
        return _parse_http_response(b"".join(chunks))
    finally:
        sock.close()


def internet_ok(timeout: float = 5.0, iface: Optional[NetInterface] = None) -> bool:
    """多目标探测，任一 2xx/3xx 即认为在线。传 iface 时绑定该网卡。"""
    probes = (
        "http://connect.rom.miui.com/generate_204",
        "http://www.baidu.com/favicon.ico",
        "http://captive.apple.com/hotspot-detect.html",
        "http://nmcheck.gnome.org/check_network_status.txt",
    )
    for url in probes:
        try:
            if iface is not None:
                status, body = http_get_bound(url, iface, timeout, headers={"User-Agent": DEFAULT_UA})
                if status >= 400:
                    continue
                low = body.lower()
                if "<html" in low and ("login" in low or "认证" in body):
                    continue
                return True
            req = urllib.request.Request(url, headers={"User-Agent": DEFAULT_UA})
            with urllib.request.urlopen(req, timeout=timeout) as r:
                if r.status < 400:
                    body_raw = r.read(4096)
                    body = body_raw.decode("utf-8", "replace")
                    # 门户劫持常返回 200 + 登录页，尝试识别
                    if "<html" in body.lower() and ("login" in body.lower() or "认证" in body):
                        continue
                    return True
        except Exception:
            continue
    return False


def human_bytes(n: Optional[float]) -> str:
    if not n:
        return "0 B"
    units = ["B", "KB", "MB", "GB", "TB"]
    f, i = float(n), 0
    while f >= 1024 and i < len(units) - 1:
        f /= 1024
        i += 1
    return f"{f:.2f} {units[i]}"


def print_online(info: Dict[str, Any]) -> None:
    if info.get("error") != "ok":
        print("   在线状态 : 未登录 / 已离线")
        return
    print("   在线状态 : 已登录")
    print(f"   账号     : {info.get('user_name')}")
    print(f"   本机 IP  : {info.get('online_ip')}")
    print(f"   套餐     : {info.get('products_name')}")
    print(f"   会话时长 : {int(info.get('sum_seconds') or 0) // 60} 分钟")
    print(f"   本次流量 : ↑{human_bytes(info.get('bytes_out'))}  ↓{human_bytes(info.get('bytes_in'))}")
    print(f"   累计流量 : {human_bytes(info.get('all_bytes'))}")
    print(f"   余额     : {info.get('user_balance')} 元")
    add = int(info.get("add_time") or 0)
    if add:
        print(f"   上线时间 : {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(add))}")


# ----------------------------------------------------------------------------
# 子命令
# ----------------------------------------------------------------------------
def cmd_probe(args, cfg) -> int:
    c = SrunClient(args.portal, args.ac_id, args.timeout)
    print(f"== 门户探测: {c.portal} ==")
    print(f"   默认路由 IP : {default_local_ip() or '未知'}")
    targets = targets_for(cfg, args.iface or "")
    named = order_interfaces(list_interfaces(), default_local_ip(c.portal))
    print(f"   可用网卡    : {len(named)} 张" + ("（" + "、".join(f"{t.name}={t.ip}" for t in named) + "）" if named else ""))
    try:
        print(f"   门户 ac_id  : {c.portal_ac_id()} (配置使用 {c.ac_id})")
    except Exception as e:
        print(f"   门户 ac_id  : 解析失败 {e}")
    probe_user = str(cfg.get("user", "") or args.user or "test")
    for target in targets:
        label = target_label(target)
        cc = c.for_interface(target)
        try:
            ch = cc.get_challenge(probe_user)
            print(f"[{label}] 服务器视角IP: {ch.get('client_ip')}")
            print(f"[{label}] challenge   : {ch.get('challenge')}")
            print(f"[{label}] srun_ver    : {ch.get('srun_ver')}")
            print(f"[{label}] 有效期      : {ch.get('expire')} s")
        except Exception as e:
            print(f"[{label}] challenge 获取失败: {e}")
        print(f"[{label}] 外网连通    : {'✅ 通' if internet_ok(4, target) else '❌ 不通'}")
    print("-- 在线信息 --")
    for target in targets:
        label = target_label(target)
        cc = c.for_interface(target)
        if target is not None:
            print(f"[{label}]")
        print_online(cc.online_info())
    return 0


def _credentials(args, cfg) -> Tuple[str, str]:
    user = args.user or str(cfg.get("user", "") or "")
    pwd = resolve_password(args.password, cfg)
    return user, pwd


def _resolve_account_password(user: str, raw: str) -> str:
    if not raw:
        return ""
    if raw.startswith("keychain:"):
        return read_keychain(raw.split(":", 1)[1], user)
    if raw in ("-", "stdin"):
        return getpass.getpass("校园网密码: ")
    return raw


def interface_credentials(cfg: Dict[str, Any], iface: Optional[NetInterface],
                          preferred_user: str = "", preferred_password: str = "") -> Tuple[str, str, bool]:
    """返回某张网卡生效的 (user, pwd, free)。

    先按网卡名、再按 IP 匹配 interface_accounts，未命中或账号留空回退全局；
    mode=free 表示免费区域，免登录，填了账号也不使用。
    """
    accounts = cfg.get("interface_accounts") or {}
    entry: Dict[str, Any] = {}
    if isinstance(accounts, dict) and iface is not None:
        found = accounts.get(iface.name)
        if not isinstance(found, dict):
            found = accounts.get(iface.ip)
        if isinstance(found, dict):
            entry = found
    free = str(entry.get("mode", "") or "").lower() == "free"
    user = str(entry.get("user", "") or "").strip() or preferred_user or str(cfg.get("user", "") or "")
    entry_user = str(entry.get("user", "") or "").strip()
    if preferred_password:
        pwd = resolve_password(preferred_password, cfg)
    else:
        raw = str(entry.get("password", "") or "")
        if raw:
            pwd = _resolve_account_password(user, raw)
        elif entry_user:
            # 独立账号但密码留空：不回退全局密码
            pwd = ""
        else:
            pwd = resolve_password("", cfg)
    if free:
        return user, "", True
    return user, pwd, False


def cmd_login(args, cfg) -> int:
    base = SrunClient(args.portal, args.ac_id, args.timeout)
    targets = [None] if args.ip else targets_for(cfg, args.iface or "")
    multi = len(targets) > 1 or (len(targets) == 1 and targets[0] is not None)
    all_ok = True
    for target in targets:
        prefix = f"[{target_label(target)}] " if multi else ""
        user, pwd, free = interface_credentials(
            cfg, target, args.user or "", args.password or "")
        if free:
            print(f"{prefix}免登录（免费区域），无需登录")
            continue
        if not user or not pwd:
            print(f"{prefix}缺少账号/密码：--user/--password，config.json，或环境变量 SRUN_USER/SRUN_PASS")
            all_ok = False
            continue
        c = base.for_interface(target)
        res = c.login(user, pwd, ip=args.ip, hmd5_mode=args.hmd5_mode,
                      os_name=args.os_name, name=args.name_platform,
                      double_stack=args.double_stack, trust_online=not args.strict)
        print(prefix + str(res))
        if args.show_raw and res.raw:
            print(json.dumps(res.raw, ensure_ascii=False, indent=2))
        all_ok = all_ok and res.ok
        if res.ok:
            info = c.online_info()
            if not multi:
                time.sleep(0.5)
                print_online(info)
            elif info.get("error") == "ok":
                print(f"   会话: {info.get('online_ip')} · {info.get('products_name')} · "
                      f"{int(info.get('sum_seconds') or 0) // 60} 分钟")
    return 0 if all_ok else 1


def cmd_logout(args, cfg) -> int:
    base = SrunClient(args.portal, args.ac_id, args.timeout)
    targets = [None] if args.ip else targets_for(cfg, args.iface or "")
    multi = len(targets) > 1 or (len(targets) == 1 and targets[0] is not None)
    all_ok = True
    for target in targets:
        c = base.for_interface(target)
        ip = args.ip
        if not ip:
            ip = c.online_info().get("online_ip", "")
        acct_user, _pwd, _free = interface_credentials(cfg, target, args.user or "", args.password or "")
        resp = c.logout(acct_user or args.user or str(cfg.get("user", "") or ""), ip)
        err = str(resp.get("error", ""))
        ok = err in SUCCESS_ERRORS
        prefix = f"[{target_label(target)}] " if multi else ""
        print(prefix + ("✅ 已下线" if ok else f"❌ 下线失败: {err} {ERROR_MSG.get(err, '')}"))
        if args.show_raw:
            print(json.dumps(resp, ensure_ascii=False, indent=2))
        all_ok = all_ok and ok
    return 0 if all_ok else 1


def cmd_status(args, cfg) -> int:
    base = SrunClient(args.portal, args.ac_id, args.timeout)
    targets = targets_for(cfg, args.iface or "")
    multi = len(targets) > 1 or (len(targets) == 1 and targets[0] is not None)
    healthy = False
    for target in targets:
        c = base.for_interface(target)
        if multi:
            print(f"== {target_label(target)} ==")
        user, _pwd, free = interface_credentials(cfg, target)
        print(f"   账号     : {'免登录（免费区域）' if free else (user or '未配置')}")
        info = c.online_info()
        print_online(info)
        ok = internet_ok(5, target)
        print(f"   外网连通 : {'✅' if ok else '❌'}")
        if ok or info.get("error") == "ok":
            healthy = True
    return 0 if healthy else 1


def cmd_daemon(args, cfg) -> int:
    interval = max(10, int(args.interval or cfg.get("interval", 60)))
    base = SrunClient(args.portal, args.ac_id, args.timeout)
    log.info("守护启动 账号=%s 门户=%s ac_id=%s 间隔=%ss hmd5=%s 网卡=%s",
             args.user or cfg.get("user", "") or "按网卡配置",
             base.portal, base.ac_id, interval, args.hmd5_mode,
             "自动发现" if not args.iface else args.iface)
    fails: Dict[str, int] = {}
    while True:
        try:
            targets = targets_for(cfg, args.iface or "")
            all_ok = True
            for target in targets:
                key = target.ip if target is not None else "default"
                label = target_label(target)
                prefix = f"[{label}] " if target is not None else ""
                c = base.for_interface(target)
                user, pwd, free = interface_credentials(
                    cfg, target, args.user or "", args.password or "")
                try:
                    if internet_ok(4, target):
                        fails[key] = 0
                        log.debug("%s网络正常", prefix)
                    elif free:
                        fails[key] = 0
                        log.debug("%s免费区域免登录，但外网不通", prefix)
                    elif not user or not pwd:
                        fails[key] = fails.get(key, 0) + 1
                        all_ok = False
                        log.warning("%s断网且未配置账号/密码（免费区域可在托盘菜单「网卡账号」里设为免登录）", prefix)
                    else:
                        res = c.login(user, pwd, hmd5_mode=args.hmd5_mode, trust_online=True)
                        log.info("%s检测到断网 → %s", prefix, res)
                        fails[key] = 0 if res.ok else fails.get(key, 0) + 1
                        all_ok = all_ok and res.ok
                        if fails[key] >= 3:
                            log.warning("%s连续失败 %d 次，退避 120s 后重试", prefix, fails[key])
                            time.sleep(120)
                except Exception as e:
                    all_ok = False
                    log.warning("%s异常: %s", prefix, e)
            if args.once:
                return 0 if all_ok else 1
        except KeyboardInterrupt:
            log.info("已手动停止")
            return 0
        except Exception as e:
            log.warning("异常: %s", e)
            if args.once:
                return 1
        time.sleep(interval + random.uniform(0, 3))


# ----------------------------------------------------------------------------
# CLI
# ----------------------------------------------------------------------------
def build_parser() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--portal", default=None, help=f"门户地址（默认 {DEFAULT_PORTAL}）")
    common.add_argument("--ac-id", default=None, help=f"ac_id（默认 {DEFAULT_AC_ID}）")
    common.add_argument("--timeout", type=float, default=12.0)
    common.add_argument("-v", "--verbose", action="store_true")
    common.add_argument("--log", default=None, help="日志文件路径")
    common.add_argument("--iface", default=None, help="只操作指定网卡（名称或 IP）")
    common.add_argument("--show-raw", action="store_true", help="打印服务端原始响应")

    p = argparse.ArgumentParser(
        description="吉林农业大学 深澜 SRun 校园网认证客户端",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="""示例:
  python3 srun_login.py probe
  python3 srun_login.py login -u 20261794 -p '身份证后六位'
  python3 srun_login.py status
  python3 srun_login.py daemon --once -u 20261794 -p ***
  python3 srun_login.py daemon            # 常驻，读 config.json
  python3 srun_login.py logout
""")
    p.add_argument("--config", default=None, help="配置文件路径（默认同目录 config.json）")
    sub = p.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser("probe", parents=[common], help="探测门户 / ac_id / 本机 IP / 在线状态")
    sp.set_defaults(func=cmd_probe)

    sl = sub.add_parser("login", parents=[common], help="登录")
    sl.add_argument("-u", "--user", default="")
    sl.add_argument("-p", "--password", default="", help="密码，'-' 表示交互输入，keychain:服务名 表示读钥匙串")
    sl.add_argument("--ip", default="", help="指定 IP（默认由 challenge 返回）")
    sl.add_argument("--hmd5-mode", choices=["hmac", "concat"], default="hmac")
    sl.add_argument("--os-name", default="Windows 10")
    sl.add_argument("--name-platform", default="Windows")
    sl.add_argument("--double-stack", type=int, default=0)
    sl.add_argument("--strict", action="store_true", help="不把'已在线'当作成功")
    sl.set_defaults(func=cmd_login)

    so = sub.add_parser("logout", parents=[common], help="下线")
    so.add_argument("-u", "--user", default="")
    so.add_argument("--ip", default="")
    so.set_defaults(func=cmd_logout)

    ss = sub.add_parser("status", parents=[common], help="在线信息与外网连通")
    ss.set_defaults(func=cmd_status)

    sd = sub.add_parser("daemon", parents=[common], help="守护：断网自动重连")
    sd.add_argument("-u", "--user", default="")
    sd.add_argument("-p", "--password", default="")
    sd.add_argument("--interval", type=int, default=0)
    sd.add_argument("--hmd5-mode", choices=["hmac", "concat"], default="hmac")
    sd.add_argument("--once", action="store_true", help="只检查/登录一次后退出")
    sd.set_defaults(func=cmd_daemon)
    return p


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    cfg = load_config(args.config) if args.config else load_config(CONFIG_NAME)
    setup_logging(getattr(args, "verbose", False), getattr(args, "log", None))
    if args.portal is None:
        args.portal = str(cfg.get("portal", DEFAULT_PORTAL) or DEFAULT_PORTAL)
    if args.ac_id is None:
        args.ac_id = str(cfg.get("ac_id", DEFAULT_AC_ID) or DEFAULT_AC_ID)
    if not getattr(args, "user", None):
        args.user = os.environ.get("SRUN_USER", "")
    if not getattr(args, "password", None):
        args.password = os.environ.get("SRUN_PASS", "")
    try:
        return args.func(args, cfg)
    except RuntimeError as e:
        print(f"[!] {e}")
        return 3
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())
