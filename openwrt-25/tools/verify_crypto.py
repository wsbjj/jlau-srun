#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""OpenWrt 25.12 (ucode) 插件的加密链路对拍。

以仓库根目录的 srun_login.py 为参考实现，逐字节比对：
    MD5 / SHA1 / HMAC-MD5 / XXTEA / info 串 / 换表 base64 / SSO data

用法:
    python3 tools/verify_crypto.py [/path/to/ucode]
"""

import base64
import hashlib
import importlib.util
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
REPO = os.path.dirname(ROOT)
CRYPTO = os.path.join(ROOT, "root", "usr", "libexec", "jlau-srun", "crypto.uc")

sys.path.insert(0, REPO)
spec = importlib.util.spec_from_file_location("srun_ref", os.path.join(REPO, "srun_login.py"))
ref = importlib.util.module_from_spec(spec)
sys.modules["srun_ref"] = ref
spec.loader.exec_module(ref)

CASES = [
    ("20261794", "jlau-test-pass", "deadbeef" * 8),
    ("20261794", "密码Passw0rd!中文", "cafe" * 16),
    ("abc", "x", "0" * 64),
    ("学号", "含中文的密码", "0123456789abcdef" * 4),
    ("a", "b", "f" * 8),
]

DRIVER = r"""
import * as crypto from "%s";

const cases = %s;

for (let ci = 0; ci < length(cases); ci++) {
	let u = cases[ci][0], p = cases[ci][1], tok = cases[ci][2];
	printf("%%s\t%%s\t%%s\t%%s\t%%s\t%%s\n",
		crypto.md5(u + p),
		crypto.sha1(u + p + tok),
		crypto.hmac_md5(tok, p),
		hexenc(crypto.xencode(crypto.build_info_str(u, p, "10.7.224.192", "4"), tok)),
		crypto.build_info(u, p, "10.7.224.192", "4", tok),
		crypto.sso_data(u, p));
}
""" % (CRYPTO, json.dumps([[u, p, t] for u, p, t in CASES], ensure_ascii=False))


def find_ucode(argv):
    if len(argv) > 1:
        return argv[1]
    for cand in ("ucode", "/usr/bin/ucode", "/tmp/ucode-src/build/ucode"):
        if os.path.exists(cand) or subprocess.run(["sh", "-c", f"command -v {cand}"],
                                                  capture_output=True).returncode == 0:
            return cand
    return None


def main():
    ucode = find_ucode(sys.argv)
    if not ucode:
        print("找不到 ucode 解释器，请传入路径: python3 verify_crypto.py /path/to/ucode")
        return 1

    module_dir = os.path.dirname(ucode)
    out = subprocess.run([ucode, "-L", module_dir, "-e", DRIVER],
                         capture_output=True, text=True)
    if out.returncode != 0:
        print(out.stdout)
        print(out.stderr)
        return 1

    lines = [l for l in out.stdout.strip().splitlines() if "\t" in l]
    if len(lines) != len(CASES):
        print("输出行数不符", len(lines), len(CASES))
        print(out.stdout)
        return 1

    ok = True
    for (u, p, tok), line in zip(CASES, lines):
        md5, sha1, hmac, xenc, info, sso = line.split("\t")

        exp_md5 = hashlib.md5((u + p).encode()).hexdigest()
        exp_sha1 = hashlib.sha1((u + p + tok).encode()).hexdigest()
        exp_hmac = ref.hmd5_password(p, tok)
        js = json.dumps({"username": u, "password": p, "ip": "10.7.224.192",
                         "acid": "4", "enc_ver": "srun_bx1"},
                        separators=(",", ":"), ensure_ascii=False)
        exp_xenc = ref.xencode(js, tok).hex()
        exp_info = "{SRBX1}" + ref.srun_base64(ref.xencode(js, tok))
        exp_sso = base64.b64encode(
            ("zh-CN:%s:%s" % (u, hashlib.md5(p.encode()).hexdigest())).encode()).decode()

        for name, got, exp in (("md5", md5, exp_md5),
                               ("sha1", sha1, exp_sha1),
                               ("hmac-md5", hmac, exp_hmac),
                               ("xencode", xenc, exp_xenc),
                               ("info", info, exp_info),
                               ("sso", sso, exp_sso)):
            if got != exp:
                ok = False
                print(f"❌ {name}  u={u!r} p={p!r}")
                print(f"   ucode = {got[:120]}")
                print(f"   python= {exp[:120]}")

    print("✅ 全部一致" if ok else "❌ 存在差异")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
