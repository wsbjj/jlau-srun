#!/usr/bin/env ucode
// SPDX-License-Identifier: MIT
//
// jlau-srun / crypto.uc
// 深澜 SRun 认证原语，纯 ucode 实现。
//
// 为什么不用 ucode 自带的 digest 模块：
//   OpenWrt 上 ucode 的模块是按需打包的，ucode-mod-digest 并不保证在基础镜像里
//   （luci-base 只拉 fs/log/uci/ubus/math/html）。认证链路不能依赖一个可能装不上的
//   包，所以 MD5 / SHA1 / HMAC-MD5 / XXTEA / 换表 base64 全部在这里手写。
//   这也让整个认证路径只剩 ucode 核心库，K2P 上装完即可用。
//
// ucode 的整数是真正的 64 位，位运算直接可用；所有 32 位运算都在 & 0xFFFFFFFF 后收敛，
// 避免符号/溢出差异。

'use strict';

import * as math from 'math';

const M32 = 0xFFFFFFFF;

// ---------------------------------------------------------------- 小工具
function bswap(x) {
	x = ((x & 0x55555555) << 1) | ((x >> 1) & 0x55555555);
	x = ((x & 0x33333333) << 2) | ((x >> 2) & 0x33333333);
	x = ((x & 0x0F0F0F0F) << 4) | ((x >> 4) & 0x0F0F0F0F);
	x = ((x & 0x00FF00FF) << 8) | ((x >> 8) & 0x00FF00FF);
	return (((x << 16) | (x >> 16)) & M32);
}

function rol32(x, n) {
	n &= 31;
	return (((x << n) | (x >> (32 - n))) & M32);
}

function hex32(x) {
	return sprintf('%08x', x & M32);
}

// 把字符串按字节读成数组（ucode 的字符串是字节串，substr 按字节切）
function bytes_of(s) {
	let out = [];
	for (let i = 0, n = length(s); i < n; i++)
		out[i] = ord(substr(s, i, 1));
	return out;
}

function str_of(bytes) {
	let out = '';
	for (let i = 0; i < length(bytes); i++)
		out += chr(bytes[i] & 0xFF);
	return out;
}

// ---------------------------------------------------------------- MD5
const MD5_S = [
	7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
	5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
	4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
	6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21
];

const MD5_K = [];
for (let i = 0; i < 64; i++)
	MD5_K[i] = math.floor(math.abs(math.sin(i + 1)) * 4294967296) & M32;

function md5_raw(s) {
	const msg = bytes_of(s);
	const bits = length(msg) * 8;

	// padding: 0x80 + 0x00... + 64bit little-endian length
	const buf = msg;
	buf[length(buf)] = 0x80;
	while (length(buf) % 64 != 56)
		buf[length(buf)] = 0x00;

	const lo = bits & M32, hi = math.floor(bits / 4294967296) & M32;
	for (let i = 0; i < 4; i++)
		buf[length(buf)] = (lo >> (8 * i)) & 0xFF;
	for (let i = 0; i < 4; i++)
		buf[length(buf)] = (hi >> (8 * i)) & 0xFF;

	let a0 = 0x67452301, b0 = 0xEFCDAB89, c0 = 0x98BADCFE, d0 = 0x10325476;
	const w = [];

	for (let off = 0; off < length(buf); off += 64) {
		for (let j = 0; j < 16; j++) {
			const o = off + j * 4;
			w[j] = (buf[o] | (buf[o + 1] << 8) | (buf[o + 2] << 16) | (buf[o + 3] << 24)) & M32;
		}

		let A = a0, B = b0, C = c0, D = d0;

		for (let i = 0; i < 64; i++) {
			let f, g;
			if (i < 16) {
				f = (B & C) | (~B & D);
				g = i;
			}
			else if (i < 32) {
				f = (D & B) | (~D & C);
				g = (5 * i + 1) % 16;
			}
			else if (i < 48) {
				f = B ^ C ^ D;
				g = (3 * i + 5) % 16;
			}
			else {
				f = C ^ (B | ~D);
				g = (7 * i) % 16;
			}
			f = f & M32;

			const tmp = D;
			D = C;
			C = B;
			const sum = ((A + f + MD5_K[i] + w[g]) & M32);
			B = (B + rol32(sum, MD5_S[i])) & M32;
			A = tmp;
		}

		a0 = (a0 + A) & M32;
		b0 = (b0 + B) & M32;
		c0 = (c0 + C) & M32;
		d0 = (d0 + D) & M32;
	}

	const out = [];
	const words = [a0, b0, c0, d0];
	for (let wi = 0; wi < 4; wi++)
		for (let i = 0; i < 4; i++)
			out[length(out)] = (words[wi] >> (8 * i)) & 0xFF;
	return out;
}

// md5 摘要的字节数组（HMAC 内部直接用，避免 hex 往返）
function md5_bytes(s) {
	return md5_raw(s);
}

function md5_digest(s) {
	const b = md5_raw(s);
	let out = '';
	for (let i = 0; i < length(b); i++)
		out += sprintf('%02x', b[i]);
	return out;
}

// ---------------------------------------------------------------- SHA1
function sha1_digest(s) {
	const msg = bytes_of(s);
	const bits = length(msg) * 8;

	const buf = msg;
	buf[length(buf)] = 0x80;
	while (length(buf) % 64 != 56)
		buf[length(buf)] = 0x00;

	// SHA1 长度域是 64 位 **大端**（MD5 才是小端，抄错会让长消息全部验签失败）
	for (let i = 7; i >= 0; i--)
		buf[length(buf)] = (math.floor(bits / math.pow(2, 8 * i)) & 0xFF);

	let h0 = 0x67452301, h1 = 0xEFCDAB89, h2 = 0x98BADCFE, h3 = 0x10325476, h4 = 0xC3D2E1F0;
	const w = [];

	for (let off = 0; off < length(buf); off += 64) {
		for (let j = 0; j < 16; j++) {
			const o = off + j * 4;
			w[j] = ((buf[o] << 24) | (buf[o + 1] << 16) | (buf[o + 2] << 8) | buf[o + 3]) & M32;
		}
		for (let j = 16; j < 80; j++)
			w[j] = rol32(w[j - 3] ^ w[j - 8] ^ w[j - 14] ^ w[j - 16], 1);

		let a = h0, b = h1, c = h2, d = h3, e = h4;

		for (let j = 0; j < 80; j++) {
			let f, k;
			if (j < 20) {
				f = (b & c) | (~b & d);
				k = 0x5A827999;
			}
			else if (j < 40) {
				f = b ^ c ^ d;
				k = 0x6ED9EBA1;
			}
			else if (j < 60) {
				f = (b & c) | (b & d) | (c & d);
				k = 0x8F1BBCDC;
			}
			else {
				f = b ^ c ^ d;
				k = 0xCA62C1D6;
			}

			const temp = ((rol32(a, 5) + (f & M32) + e + k + w[j]) & M32);
			e = d;
			d = c;
			c = rol32(b, 30);
			b = a;
			a = temp;
		}

		h0 = (h0 + a) & M32;
		h1 = (h1 + b) & M32;
		h2 = (h2 + c) & M32;
		h3 = (h3 + d) & M32;
		h4 = (h4 + e) & M32;
	}

	return hex32(h0) + hex32(h1) + hex32(h2) + hex32(h3) + hex32(h4);
}

// ---------------------------------------------------------------- HMAC-MD5
// RFC 2104：K' = K 补齐/压缩到 64 字节，H(K' ^ opad || H(K' ^ ipad || msg))
function hmac_md5_bytes(key, msg) {
	const BS = 64;
	let kb = bytes_of(key);

	if (length(kb) > BS)
		kb = md5_raw(key);

	while (length(kb) < BS)
		kb[length(kb)] = 0;

	let inner = '', outer = '';
	for (let i = 0; i < BS; i++) {
		inner += chr(kb[i] ^ 0x36);
		outer += chr(kb[i] ^ 0x5C);
	}

	const ih = md5_raw(inner + msg);
	let tail = outer;
	for (let i = 0; i < length(ih); i++)
		tail += chr(ih[i]);

	return md5_raw(tail);
}

function hmac_md5_hex(key, msg) {
	const b = hmac_md5_bytes(key, msg);
	let out = '';
	for (let i = 0; i < length(b); i++)
		out += sprintf('%02x', b[i]);
	return out;
}

// ---------------------------------------------------------------- XXTEA
// UTF-8 字符串 -> UTF-16 code unit（等价于 JS charCodeAt）
function utf16_units(s) {
	const units = [];
	const b = bytes_of(s);
	let i = 0;

	while (i < length(b)) {
		const c = b[i];
		let cp;

		if (c < 0x80) { cp = c; i += 1; }
		else if (c < 0xE0) {
			cp = (c - 0xC0) * 64 + (b[i + 1] || 0x80) - 0x80;
			i += 2;
		}
		else if (c < 0xF0) {
			cp = (c - 0xE0) * 4096 + ((b[i + 1] || 0x80) - 0x80) * 64 + ((b[i + 2] || 0x80) - 0x80);
			i += 3;
		}
		else {
			cp = (c - 0xF0) * 262144 + ((b[i + 1] || 0x80) - 0x80) * 4096
			   + ((b[i + 2] || 0x80) - 0x80) * 64 + ((b[i + 3] || 0x80) - 0x80);
			i += 4;
		}

		if (cp >= 0x10000) {
			const v = cp - 0x10000;
			units[length(units)] = 0xD800 + math.floor(v / 1024);
			units[length(units)] = 0xDC00 + (v % 1024);
		}
		else
			units[length(units)] = cp;
	}

	return units;
}

// 深澜 xEncode：JS 的 s(a,b) 用 **按位 OR** 拼 32 位字（不是加法），
// charCode > 255 时两者结果不同，中文密码必须按 OR 处理。
function str2ints(s, include_len) {
	const out = [];
	const units = utf16_units(s);

	for (let i = 0; i < length(units); i += 4) {
		const c0 = units[i] || 0, c1 = units[i + 1] || 0;
		const c2 = units[i + 2] || 0, c3 = units[i + 3] || 0;
		out[length(out)] = ((c0 | (c1 << 8) | (c2 << 16) | (c3 << 24)) & M32);
	}
	if (include_len)
		out[length(out)] = length(units);

	return out;
}

function ints2bytes(v) {
	const out = [];
	for (let vi = 0; vi < length(v); vi++) {
		const x = v[vi];
		out[length(out)] = x & 0xFF;
		out[length(out)] = (x >> 8) & 0xFF;
		out[length(out)] = (x >> 16) & 0xFF;
		out[length(out)] = (x >> 24) & 0xFF;
	}
	return out;
}

function xencode(data, key) {
	if (data == '')
		return '';

	const v = str2ints(data, true);
	const k = str2ints(key, false);
	while (length(k) < 4)
		k[length(k)] = 0;

	const n = length(v) - 1;
	let z = v[n], y = v[0], d = 0;
	const C = 0x9E3779B9;
	let q = 6 + math.floor(52 / (n + 1));

	while (q > 0) {
		q -= 1;
		d = (d + C) & M32;
		const e = (d >> 2) & 3;

		for (let p = 0; p < n; p++) {
			y = v[p + 1];
			// 注意括号：`m + k[..] ^ z` 会先加后异或，语义完全不同
			let m = ((z >> 5) ^ ((y << 2) & M32)) & M32;
			m = (m + (((y >> 3) ^ ((z << 4) & M32)) ^ (d ^ y))) & M32;
			m = (m + (k[(p & 3) ^ e] ^ z)) & M32;
			z = (v[p] + m) & M32;
			v[p] = z;
		}

		y = v[0];
		let m = ((z >> 5) ^ ((y << 2) & M32)) & M32;
		m = (m + (((y >> 3) ^ ((z << 4) & M32)) ^ (d ^ y))) & M32;
		m = (m + (k[(n & 3) ^ e] ^ z)) & M32;
		z = (v[n] + m) & M32;
		v[n] = z;
	}

	return str_of(ints2bytes(v));
}

// ---------------------------------------------------------------- base64
const STD_ALPHA = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const SRUN_ALPHA = 'LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA';

function b64_encode(data, alpha) {
	alpha = alpha || STD_ALPHA;
	const b = bytes_of(data);
	let out = '';

	for (let i = 0; i < length(b); i += 3) {
		const has2 = (i + 1) < length(b), has3 = (i + 2) < length(b);
		const n = (b[i] << 16) | ((has2 ? b[i + 1] : 0) << 8) | (has3 ? b[i + 2] : 0);

		out += substr(alpha, (n >> 18) & 63, 1);
		out += substr(alpha, (n >> 12) & 63, 1);
		out += has2 ? substr(alpha, (n >> 6) & 63, 1) : '=';
		out += has3 ? substr(alpha, n & 63, 1) : '=';
	}

	return out;
}

function srun_b64(data) {
	return b64_encode(data, SRUN_ALPHA);
}

// ---------------------------------------------------------------- 深澜参数
const ENC_VER = 'srun_bx1';

function json_escape(s) {
	let out = '';
	const b = bytes_of(s);

	for (let bi = 0; bi < length(b); bi++) {
		const c = b[bi];
		if (c == 0x22) out += '\\"';
		else if (c == 0x5C) out += '\\\\';
		else if (c == 0x0A) out += '\\n';
		else if (c == 0x0D) out += '\\r';
		else if (c == 0x09) out += '\\t';
		else if (c < 0x20) out += sprintf('\\u%04x', c);
		else out += chr(c);
	}
	return out;
}

function build_info_str(username, password, ip, acid) {
	return '{"username":"' + json_escape(username) + '"'
	     + ',"password":"' + json_escape(password) + '"'
	     + ',"ip":"' + json_escape(ip) + '"'
	     + ',"acid":"' + json_escape(acid) + '"'
	     + ',"enc_ver":"' + ENC_VER + '"}';
}

function build_info(username, password, ip, acid, token) {
	return '{SRBX1}' + srun_b64(xencode(build_info_str(username, password, ip, acid), token));
}

function build_chksum(token, username, hmd5, ac_id, ip, n, type_, info) {
	return sha1_digest(token + username + token + hmd5 + token + ac_id + token + ip
	                 + token + n + token + type_ + token + info);
}

function md5_concat_hex(msg, key) {
	return md5_digest(msg + key);
}

// 自助服务 SSO：base64("zh-CN:<user>:<md5(password)>")，标准字母表
function sso_data(username, password) {
	return b64_encode('zh-CN:' + username + ':' + md5_digest(password), STD_ALPHA);
}

// 具名导出：`import * as m from 'crypto.uc'` 直接拿到这些函数
export { md5_digest as md5, sha1_digest as sha1, hmac_md5_hex as hmac_md5,
         md5_concat_hex as md5_concat, xencode, b64_encode as b64,
         srun_b64, build_info_str, build_info, build_chksum, sso_data };
