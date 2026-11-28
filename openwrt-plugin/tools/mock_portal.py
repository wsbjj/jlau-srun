#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""本地 mock 门户：按深澜协议校验 chksum / info，用来验证插件客户端。

用法:
    python3 tools/mock_portal.py --port 18080
    JLAU_SRUN_HTTP_BACKEND=... JLAU_SRUN_TEXT='...portal http://127.0.0.1:18080...' \
        lua files/usr/bin/jlau-srun login --json

校验项：
    * challenge 是否被正确回填到 chksum 串
    * HMAC-MD5(password, token) 是否正确
    * info 的 XXTEA + 换表 base64 是否可解回明文 JSON
"""

import argparse
import base64
import hashlib
import hmac
import json
import struct
import sys
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SRUN_ALPHA = "LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA"
STD_ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
TRANS = str.maketrans(SRUN_ALPHA, STD_ALPHA)

TRANS_SSO = str.maketrans(STD_ALPHA, STD_ALPHA)  # SSO 用标准字母表
USER = "20261794"
PWD = "jlau-test-pass"
TOKEN = "b" * 64
CLIENT_IP = "10.7.224.192"

state = {"online": False, "logins": 0, "failures": []}


# --------------------------------------------------------------- XXTEA 解密
def _str2ints(s, include_len):
    codes = [ord(c) for c in s]
    v = []
    for i in range(0, len(codes), 4):
        chunk = codes[i:i + 4] + [0] * (4 - len(codes[i:i + 4]))
        v.append((chunk[0] | chunk[1] << 8 | chunk[2] << 16 | chunk[3] << 24) & 0xFFFFFFFF)
    if include_len:
        v.append(len(codes))
    return v


def _ints2str(v):
    out = []
    for x in v:
        out.append(chr(x & 0xFF))
        out.append(chr((x >> 8) & 0xFF))
        out.append(chr((x >> 16) & 0xFF))
        out.append(chr((x >> 24) & 0xFF))
    return "".join(out)


def xdecode(data, key):
    """XXTEA 解密（与门户 xEncode 互逆），返回 UTF-16LE 解出的字符串。"""
    if not data:
        return ""
    v = list(struct.unpack("<%dI" % (len(data) // 4), data))
    k = _str2ints(key, False)
    while len(k) < 4:
        k.append(0)
    mask = 0xFFFFFFFF
    n = len(v) - 1
    delta = 0x9E3779B9
    q = 6 + 52 // (n + 1)
    total = (q * delta) & mask
    y = v[0]

    def mx(z, y, total, p):
        m = ((z >> 5) ^ ((y << 2) & mask)) & mask
        m = (m + ((((y >> 3) ^ ((z << 4) & mask)) ^ (total ^ y)) & mask)) & mask
        m = (m + ((k[(p & 3) ^ ((total >> 2) & 3)] ^ z) & mask)) & mask
        return m

    while total != 0:
        e = (total >> 2) & 3
        for p in range(n, 0, -1):
            z = v[p - 1]
            v[p] = (v[p] - mx(z, y, total, p)) & mask
            y = v[p]
        z = v[n]
        v[0] = (v[0] - mx(z, y, total, 0)) & mask
        y = v[0]
        total = (total - delta) & mask

    # 门户 l() 的逆过程：每个 32bit 拆成 4 个"字符"，一个字节一个码位（ASCII 等价）
    raw = b"".join(struct.pack("<I", x & mask) for x in v)
    length = v[-1]
    return raw[:length].decode("latin-1")


def decode_info(info):
    assert info.startswith("{SRBX1}")
    b = info[len("{SRBX1}"):].translate(TRANS)
    return json.loads(xdecode(base64.b64decode(b), TOKEN))


# ------------------------------------------------------------------ handler
class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, fmt, *args):
        pass

    def _jsonp(self, obj):
        body = ("cb(" + json.dumps(obj) + ")").encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/javascript")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = dict(urllib.parse.parse_qsl(u.query))

        if u.path == "/cgi-bin/get_challenge":
            return self._jsonp({
                "challenge": TOKEN, "client_ip": CLIENT_IP, "ecode": 0, "error": "ok",
                "error_msg": "", "expire": "60", "online_ip": CLIENT_IP, "res": "ok",
                "srun_ver": "SRunCGIAuthIntfSvr V1.18 B20191227", "st": 1731654030,
            })

        if u.path == "/cgi-bin/rad_user_info":
            if not state["online"]:
                return self._jsonp({"error": "not_online_error", "res": "fail"})
            return self._jsonp({
                "error": "ok", "res": "ok", "user_name": USER, "online_ip": CLIENT_IP,
                "products_name": "20元包月-学生", "sum_seconds": 120, "bytes_in": 4096,
                "bytes_out": 1024, "all_bytes": 20480, "user_balance": 12.5,
                "add_time": 1731654030,
            })

        if u.path == "/cgi-bin/srun_portal":
            action = q.get("action")
            if action == "logout":
                state["online"] = False
                return self._jsonp({"error": "ok", "res": "ok"})
            return self._login(q)

        if u.path == "/site/sso":
            data = q.get("data", "")
            try:
                plain = base64.b64decode(data.translate(TRANS_SSO)).decode()
            except Exception:
                return self.send_error(400)
            expect_suffix = ":" + hashlib.md5(PWD.encode()).hexdigest()
            if not plain.startswith("zh-CN:" + USER) or not plain.endswith(expect_suffix):
                return self.send_error(403)
            self.send_response(302)
            self.send_header("Location", "/home")
            self.send_header("Set-Cookie", "PHPSESSID_8800=fakesession; path=/")
            self.end_headers()
            return

        if u.path == "/home":
            rows = ""
            if state["online"]:
                rows = (
                    "<tr><td>20261794</td><td>10.7.224.192</td><td>::</td>"
                    "<td>2026-11-19 19:19:47</td><td>171.642G</td><td>153时36分40秒</td>"
                    "<td>06-D4-86-CE-38-B5</td><td>IPOE</td></tr>"
                )
            body = ("<html><body><table class='table'>"
                    "<tr><th>用户名</th><th>IP地址</th><th>IPV6地址</th><th>上线时间</th>"
                    "<th>已用流量</th><th>已用时长</th><th>MAC地址</th><th>登录类型</th></tr>"
                    + rows + "</table></body></html>").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return

        if u.path == "/cgi-bin/rad_user_dm":
            expect = hashlib.sha1(
                (q.get("time", "") + q.get("username", "") + q.get("ip", "") +
                 str(q.get("unbind", "0")) + q.get("time", "")).encode()).hexdigest()
            if q.get("sign") != expect:
                return self._jsonp({"error": "sign_error", "res": "fail"})
            state["online"] = False
            return self._jsonp({"error": "ok", "res": "ok"})

        self.send_error(404)

    # ---------------------------------------------------------- 登录校验
    def _login(self, q):
        def bad(msg, code="chksum_error"):
            state["failures"].append(msg)
            return self._jsonp({"error": code, "error_msg": msg, "res": "fail", "ecode": 6})

        for k in ("username", "password", "ac_id", "ip", "info", "chksum", "n", "type"):
            if k not in q:
                return bad("missing " + k, "missing_required_parameters_error")

        pw_field = q["password"]
        if not pw_field.startswith("{MD5}"):
            return bad("password 前缀缺失")
        hmd5 = pw_field[len("{MD5}"):]
        exp_hmd5 = hmac.new(TOKEN.encode(), PWD.encode(), hashlib.md5).hexdigest()
        if hmd5 != exp_hmd5:
            return bad("password HMAC-MD5 不一致")

        raw = (TOKEN + q["username"] + TOKEN + hmd5 + TOKEN + q["ac_id"] + TOKEN + q["ip"] +
               TOKEN + q["n"] + TOKEN + q["type"] + TOKEN + q["info"])
        if hashlib.sha1(raw.encode()).hexdigest() != q["chksum"]:
            return bad("chksum 不一致")

        try:
            info = decode_info(q["info"])
        except Exception as e:  # noqa: BLE001
            return bad("info 解码失败: %r" % (e,), "info_error")

        if info.get("username") != USER or info.get("password") != PWD:
            return bad("info 内账号/密码不符")
        if info.get("ip") != CLIENT_IP or info.get("acid") != q["ac_id"]:
            return bad("info 内 ip/acid 不符")
        if info.get("enc_ver") != "srun_bx1":
            return bad("enc_ver 不符")

        state["online"] = True
        state["logins"] += 1
        return self._jsonp({
            "error": "ok", "res": "ok", "srun_ver": "SRunCGIAuthIntfSvr V1.18 B20191227",
            "client_ip": CLIENT_IP, "online_ip": CLIENT_IP, "ploy_msg": "E0000 认证成功",
            "suc_msg": "login_ok",
        })


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=18080)
    ap.add_argument("--check", action="store_true", help="跑完一轮自检后退出")
    args = ap.parse_args()

    srv = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print("mock portal on http://127.0.0.1:%d" % args.port, file=sys.stderr)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        if state["failures"]:
            print("FAILURES:", state["failures"], file=sys.stderr)
            return 1
        print("logins=%d online=%s" % (state["logins"], state["online"]), file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
