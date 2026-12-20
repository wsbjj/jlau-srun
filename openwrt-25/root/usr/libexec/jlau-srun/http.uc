#!/usr/bin/env ucode
// SPDX-License-Identifier: MIT
//
// jlau-srun / http.uc
// 极简 HTTP 客户端。校园网门户是纯 http，不需要 TLS。
//
// 后端优先级（可用环境变量 JLAU_SRUN_HTTP_BACKEND 覆盖）：
//   1. uclient-fetch  —— OpenWrt base 自带，默认选择
//   2. wget (busybox) —— 兜底
//   3. curl           —— 兜底（还能顺带取到 Set-Cookie）
//
// 说明：ucode 没有多返回值（`let a, b = f()` 不会解构成元组），
// 所以统一返回 `{ ok, status, body, cookies, err }`。

'use strict';

import * as fs from 'fs';
import * as math from 'math';

const DEFAULT_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 '
                 + '(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36';

let backend_cache = null;

function imax(a, b) {
	return (a > b) ? a : b;
}

function which(cmd) {
	const p = fs.popen(`command -v ${cmd} 2>/dev/null`, 'r');
	if (!p)
		return null;

	const out = trim(p.read('all') || '');
	p.close();
	return (out != '') ? out : null;
}

function detect_backend() {
	if (backend_cache)
		return backend_cache;

	const forced = getenv('JLAU_SRUN_HTTP_BACKEND');
	if (forced)
		return (backend_cache = forced);

	if (which('uclient-fetch'))
		backend_cache = 'uclient-fetch';
	else if (which('wget'))
		backend_cache = 'wget';
	else if (which('curl'))
		backend_cache = 'curl';
	else
		backend_cache = 'none';

	return backend_cache;
}

function shquote(s) {
	return "'" + replace('' + s, "'", "'\\''") + "'";
}

function urlencode(s) {
	s = '' + s;
	let out = '';

	for (let i = 0; i < length(s); i++) {
		const c = substr(s, i, 1);
		if (match(c, /^[A-Za-z0-9_.~-]$/))
			out += c;
		else
			out += sprintf('%%%02X', ord(c));
	}

	return out;
}

// ---------------------------------------------------------------- popen 后端
function popen_get(url, opts, timeout, backend_override) {
	const backend = backend_override || detect_backend();
	const t = sprintf('%d', imax(1, int(timeout || 8)));
	const ua = opts.ua || DEFAULT_UA;

	// 额外请求头（目前只用到 Cookie）
	let extra = '';
	if (opts.headers) {
		const hk = keys(opts.headers);
		for (let i = 0; i < length(hk); i++) {
			const h = `${hk[i]}: ${opts.headers[hk[i]]}`;
			extra += (backend == 'curl') ? (' -H ' + shquote(h))
			                             : (' --header=' + shquote(h));
		}
	}

	let cmd, with_status = false, with_headers = false;

	if (backend == 'uclient-fetch') {
		cmd = `uclient-fetch -T ${t} -O - --user-agent=${shquote(ua)}${extra} ${shquote(url)} 2>/dev/null`;
	}
	else if (backend == 'wget') {
		cmd = `wget -T ${t} -O - --header=${shquote('User-Agent: ' + ua)}${extra} ${shquote(url)} 2>/dev/null`;
	}
	else if (backend == 'curl') {
		let iface_arg = '';
		if (opts.interface && opts.interface != '')
			iface_arg = ' --interface ' + shquote(opts.interface);
		// -D - 把响应头也写到 stdout，-w 追加状态码，这样能取 Set-Cookie
		cmd = `curl -sS -m ${t} -A ${shquote(ua)}${extra} -D - -w '\\n%{http_code}'${iface_arg} ${shquote(url)} 2>/dev/null`;
		with_status = true;
		with_headers = true;
	}
	else {
		return { ok: false, err: '没有可用的 HTTP 后端（缺 uclient-fetch / wget / curl）' };
	}

	const p = fs.popen(cmd, 'r');
	if (!p)
		return { ok: false, err: '命令执行失败: ' + cmd };

	let body = p.read('all') || '';
	const rc = p.close();
	const cookies = [];

	let status = (rc == 0) ? 200 : 0;

	if (with_status) {
		const code = match(body, /[^0-9]([0-9][0-9][0-9])[ \t\r\n]*$/);
		if (code) {
			status = int(code[1]);
			body = replace(body, /[ \t\r\n]*[0-9][0-9][0-9][ \t\r\n]*$/, '');
		}
	}

	if (with_headers) {
		// curl -D - 可能有多段响应头（302 之后又 200），逐段剥掉并收集 Cookie
		let guard = 0;
		while (guard++ < 10) {
			if (index(body, 'HTTP/') != 0)
				break;

			let sep = index(body, '\r\n\r\n'), seplen = 4;
			if (sep < 0) {
				sep = index(body, '\n\n');
				seplen = 2;
			}
			if (sep < 0)
				break;

			const hdrs = substr(body, 0, sep);
			const ck = match(hdrs, /[Ss]et-[Cc]ookie:[ \t]*([^\r\n]+)/g);
			if (ck) {
				for (let i = 0; i < length(ck); i++) {
					const kv = match(ck[i], /([^;]+)/);
					if (kv)
						push(cookies, trim(kv[1]));
				}
			}

			body = substr(body, sep + seplen);
		}
	}

	body = replace(body, /^\n+/, '');

	if (status == 0 || status >= 400)
		return { ok: false, status: status, body: body, cookies: cookies, err: 'HTTP ' + status };

	return { ok: true, status: status, body: body, cookies: cookies };
}

// ---------------------------------------------------------------- 对外接口
export function get(url, opts) {
	opts = opts || {};
	if (opts.interface && opts.interface != '') {
		if (which('curl'))
			return popen_get(url, opts, opts.timeout || 8, 'curl');
		return { ok: false, err: '多网卡绑定需要 curl（opkg install curl）' };
	}
	return popen_get(url, opts, opts.timeout || 8, detect_backend());
}

// 解析 `cb({...})` / 裸 JSON，返回 { ok, data, err }
export function parse_jsonp(text) {
	if (type(text) != 'string' || text == '')
		return { ok: false, err: '空响应' };

	const s = index(text, '{');
	const e = rindex(text, '}');
	if (s < 0 || e < s)
		return { ok: false, err: '非 JSON 响应: ' + substr(text, 0, 80) };

	const data = json(substr(text, s, e - s + 1));
	if (data == null)
		return { ok: false, err: 'JSON 解析失败: ' + substr(text, s, 120) };

	return { ok: true, data: data };
}

export { detect_backend, urlencode, DEFAULT_UA };
