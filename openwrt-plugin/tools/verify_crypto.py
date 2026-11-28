#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""交叉验证：Python 参考实现 vs 插件里的纯 Lua 实现（core.lua）。

用法: python3 tools/verify_crypto.py /path/to/lua
无参数时仅在存在本地 Lua 解释器时运行。
"""
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CORE = os.path.join(ROOT, "files", "usr", "lib", "lua", "jlau-srun", "core.lua")

sys.path.insert(0, os.path.dirname(ROOT))
sys.path.insert(0, os.path.join(ROOT))
# 复用仓库根目录的参考实现
sys.path.insert(0, os.path.abspath(os.path.join(ROOT, "..")))

import importlib.util

ref_path = os.path.abspath(os.path.join(ROOT, "..", "srun_login.py"))
spec = importlib.util.spec_from_file_location("srun_login", ref_path)
ref = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = ref
spec.loader.exec_module(ref)

CASES = [
    ("", ""),
    ("abc", "abc"),
    ("The quick brown fox jumps over the lazy dog", "x"),
    ("密码Passw0rd!中文", "challenge-key"),
    ("20261794", "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
]

LUA_DRIVER = r"""
package.path = "%s/?.lua;" .. package.path
local core = dofile("%s")
local function esc(s) return (s:gsub(".", function(c) return string.format("%%02x", c:byte()) end)) end
local n = 0
for line in io.lines("%s") do
  n = n + 1
  local u, p, t = line:match("^(.-)\t(.-)\t(.*)$")
  local token = t
  print(string.format("%%s\t%%s\t%%s\t%%s\t%%s\t%%s",
    core.md5_hex(u .. p),
    core.sha1_hex(u .. p .. token),
    core.hmac_md5_hex(token, p),
    esc(core.xencode(core.build_info_str(u, p, "10.7.224.192", "4"), token)),
    core.build_info(u, p, "10.7.224.192", "4", token),
    core.srun_b64(core.xencode(core.build_info_str(u, p, "10.7.224.192", "4"), token))
  ))
end
""" % (os.path.join(ROOT, "files", "usr", "lib", "jlau-srun"), CORE, "/tmp/jlau_cases.tsv")


def main():
    lua = sys.argv[1] if len(sys.argv) > 1 else "lua"
    try:
        subprocess.run([lua, "-v"], capture_output=True, check=True)
    except Exception:
        print("未找到 Lua 解释器，跳过（插件运行时由 OpenWrt 的 lua 提供）")
        return 0

    with open("/tmp/jlau_cases.tsv", "w", encoding="utf-8") as f:
        for u, p in CASES:
            f.write("%s\t%s\t%s\n" % (u, p, "deadbeefcafe" * 5))

    out = subprocess.run([lua, "-e", LUA_DRIVER], capture_output=True, text=True)
    if out.returncode != 0:
        print(out.stderr)
        return 1
    lines = [l for l in out.stdout.strip().splitlines() if l]
    assert len(lines) == len(CASES), (len(lines), len(CASES))

    ok = True
    for (u, p), line in zip(CASES, lines):
        md5, sha1, hmac, xenc_hex, info, srun_b64 = line.split("\t")
        token = "deadbeefcafe" * 5
        exp_md5 = ref.hashlib.md5((u + p).encode()).hexdigest()
        exp_sha1 = ref.hashlib.sha1((u + p + token).encode()).hexdigest()
        exp_hmac = ref.hmd5_password(p, token)
        exp_xenc = ref.xencode(ref.build_info_str(u, p) if False else json.dumps({
            "username": u, "password": p, "ip": "10.7.224.192", "acid": "4", "enc_ver": "srun_bx1",
        }, separators=(",", ":"), ensure_ascii=False), token).hex()
        exp_info = ref.build_info(u, p, "10.7.224.192", "4", token)

        checks = [
            ("md5", md5, exp_md5),
            ("sha1", sha1, exp_sha1),
            ("hmac-md5", hmac, exp_hmac),
            ("xencode", xenc_hex, exp_xenc),
            ("info", info, exp_info),
        ]
        for name, got, exp in checks:
            if got != exp:
                ok = False
                print(f"❌ {name} u={u!r} p={p!r}\n   lua={got}\n   py ={exp}")
        if len(srun_b64) != len(exp_info) - len("{SRBX1}"):
            ok = False
            print(f"❌ srun_b64 长度不符: {len(srun_b64)}")

    print("✅ 全部一致" if ok else "❌ 存在差异")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
