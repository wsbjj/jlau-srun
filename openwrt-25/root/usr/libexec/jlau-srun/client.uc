#!/usr/bin/env ucode
// SPDX-License-Identifier: MIT
//
// jlau-srun / client.uc
// 深澜 SRun 门户客户端（吉林农业大学 http://202.198.1.80）。
//
// 所有函数返回对象 { ok, ... }，不抛异常——守护进程要能在任何失败下继续跑。

'use strict';

import * as crypto from './crypto.uc';
import * as http from './http.uc';

const CGI = '/cgi-bin';
const N_PARAM = '200';
const TYPE_PARAM = '1';

const ERROR_ZH = {
	ok: '成功',
	'': '成功',
	login_error: '登录失败',
	logout_error: '下线失败',
	password_error: '账号或密码错误',
	chksum_error: '校验和错误（加密链路不匹配）',
	sign_error: '签名校验失败',
	info_error: 'info 解密失败',
	ip_already_online_error: '该 IP 已在线',
	not_online_error: '该 IP 当前不在线',
	user_not_found: '用户不存在',
	no_response_data_error: 'AC/Radius 无响应（多为该 IP 已在线）',
	E2901: '账号或密码错误',
	E2902: '账号已欠费',
	E2903: '账号已停机',
	E2904: '账号被禁用',
	E2553: '密码错误次数过多，账号被锁',
	E2606: 'IP 已被其他账号绑定',
	E2610: '在线设备数超限',
	network: '网络不可达',
	parse: '响应无法解析',
};

export function error_zh(key) {
	key = '' + (key || '');
	if (key in ERROR_ZH)
		return ERROR_ZH[key];
	return '未知错误: ' + key;
}

function qs(pairs) {
	let out = '';
	for (let i = 0; i < length(pairs); i++) {
		if (pairs[i][1] == null)
			continue;
		out += (out == '' ? '' : '&') + pairs[i][0] + '=' + http.urlencode(pairs[i][1]);
	}
	return out;
}

// ---------------------------------------------------------------- HTML 表格
// POSIX ERE 没有惰性量词，`<td[^>]*>.*</td>` 会一路吃到最后一个 </td>，
// 所以这里手写扫描：逐段按 <tr>/<td> 边界切开。
function slice_tag(html, from, tag) {
	const open = '<' + tag;
	const close = '</' + tag + '>';
	const s = index(html, close, from);
	if (s < 0)
		return null;
	return { start: from, end: s, next: s + length(close) };
}

function parse_device_table(html) {
	const rows = [];
	let pos = 0;

	while (true) {
		const tr_s = index(html, '<tr', pos);
		if (tr_s < 0)
			break;

		const gt = index(html, '>', tr_s);
		if (gt < 0)
			break;

		const tr_e = index(html, '</tr>', gt);
		if (tr_e < 0)
			break;

		const inner = substr(html, gt + 1, tr_e - gt - 1);
		const cells = [];
		let cpos = 0;

		while (true) {
			const td_s = index(inner, '<td', cpos);
			if (td_s < 0)
				break;

			const td_gt = index(inner, '>', td_s);
			if (td_gt < 0)
				break;

			const td_e = index(inner, '</td>', td_gt);
			if (td_e < 0)
				break;

			let txt = substr(inner, td_gt + 1, td_e - td_gt - 1);
			txt = replace(txt, /<[^>]*>/g, '');
			txt = replace(txt, /&nbsp;/g, ' ');
			push(cells, trim(txt));

			cpos = td_e + 5;
		}

		if (length(cells) >= 6 && match(cells[0], /^[0-9]+$/))
			push(rows, {
				user: cells[0], ip: cells[1], ipv6: cells[2] || '',
				since: cells[3] || '', traffic: cells[4] || '',
				duration: cells[5] || '', mac: cells[6] || ''
			});

		pos = tr_e + 5;
	}

	return rows;
}

// ---------------------------------------------------------------- 客户端
// 用普通对象 + 闭包函数，不引入 class（ucode 的 class 支持有限且没必要）
export function create(cfg) {
	const portal = replace(cfg.portal || 'http://202.198.1.80', /\/+$/, '');
	const ac_id = '' + (cfg.ac_id || '4');
	const timeout = int(cfg.timeout || 8);
	const ua = cfg.ua || http.DEFAULT_UA;
	const hmd5_mode = cfg.hmd5_mode || 'hmac';
	const iface = cfg.interface || '';

	let sso = cfg.sso || '';
	if (sso == '') {
		const host = match(portal, /^https?:\/\/([^\/:]+)/);
		if (host)
			sso = 'http://' + host[1] + ':8800';
	}

	function _get(path, pairs) {
		let url = portal + path;
		if (pairs && length(pairs) > 0)
			url += '?' + qs(pairs);
		return http.get(url, { ua: ua, timeout: timeout, interface: iface });
	}

	function get_challenge(username) {
		const res = _get(CGI + '/get_challenge', [
			['callback', 'cb'], ['username', username], ['ip', '']
		]);
		if (!res.ok)
			return { ok: false, err: res.err || '请求失败' };

		const p = http.parse_jsonp(res.body);
		if (!p.ok)
			return { ok: false, err: p.err };

		const v = p.data;
		if (v.error && v.error != '' && v.error != 'ok')
			return { ok: false, err: error_zh(v.error) + ' (' + (v.error_msg || '') + ')' };

		if (!v.challenge || v.challenge == '')
			return { ok: false, err: 'challenge 为空' };

		return { ok: true, challenge: v.challenge, client_ip: v.client_ip || v.online_ip || '',
		         srun_ver: v.srun_ver || '', raw: v };
	}

	function rad_user_info() {
		const res = _get(CGI + '/rad_user_info', [['callback', 'cb']]);
		if (!res.ok)
			return { error: 'network' };

		const p = http.parse_jsonp(res.body);
		if (!p.ok)
			return { error: 'parse' };

		return p.data;
	}

	function is_online() {
		const info = rad_user_info();
		return { online: (info.error == 'ok' && (info.online_ip || '') != ''), info: info };
	}

	function login(username, password) {
		if (!username || username == '')
			return { ok: false, err: 'no_user', msg: '未配置账号' };

		const ch = get_challenge(username);
		if (!ch.ok)
			return { ok: false, err: 'challenge', msg: '获取 challenge 失败: ' + ch.err };

		const token = ch.challenge;
		const ip = ch.client_ip;
		if (ip == '')
			return { ok: false, err: 'no_ip', msg: '未取到本机校园网 IP（是否已连上校园网？）' };

		const hmd5 = (hmd5_mode == 'concat')
			? crypto.md5_concat(password, token)
			: crypto.hmac_md5(token, password);

		const info = crypto.build_info(username, password, ip, ac_id, token);
		const chksum = crypto.build_chksum(token, username, hmd5, ac_id, ip, N_PARAM, TYPE_PARAM, info);

		const res = _get(CGI + '/srun_portal', [
			['action', 'login'],
			['username', username],
			['password', '{MD5}' + hmd5],
			['ac_id', ac_id],
			['ip', ip],
			['chksum', chksum],
			['info', info],
			['n', N_PARAM],
			['type', TYPE_PARAM],
			['os', cfg.os_name || 'Windows 10'],
			['name', cfg.os_name_short || 'Windows'],
			['double_stack', cfg.double_stack || '0'],
			['callback', 'cb'],
		]);

		if (!res.ok)
			return { ok: false, err: 'network', ip: ip, msg: '登录请求失败: ' + res.err };

		const p = http.parse_jsonp(res.body);
		if (!p.ok)
			return { ok: false, err: 'parse', ip: ip, msg: p.err };

		const v = p.data;
		const e = '' + (v.error || '');
		const suc = '' + (v.suc_msg || '');
		const ploy = '' + (v.ploy_msg || '');
		const emsg = '' + (v.error_msg || '');

		if (e == '' || e == 'ok') {
			if (match(suc, /already/) != null)
				return { ok: true, err: suc, ip: ip, msg: '该 IP 已在线，无需重复登录', raw: v };

			const good = (ploy == '' || substr(ploy, 0, 5) == 'E0000');
			return { ok: true, err: e, ip: ip, msg: good ? '登录成功' : ploy, raw: v };
		}

		// 该 IP 已有计费会话时 AC 可能不回数据，回查在线状态
		if (emsg == 'no_response_data_error' || e == 'login_error') {
			const st = is_online();
			if (st.online && ((st.info.online_ip || '') == ip || (st.info.online_ip || '') == ''))
				return { ok: true, err: e, ip: ip, raw: v,
				         msg: '该 IP 已有在线会话（' + (st.info.user_name || '') + '）' };
		}

		const key = (emsg != '') ? emsg : e;
		return { ok: false, err: key, ip: ip, raw: v, msg: error_zh(key) };
	}

	// 下线：门户 logout 对本机计费会话常回 login_error，改走 rad_user_dm
	function logout(username) {
		const info = rad_user_info();
		const online = (info.error == 'ok');

		if (!online)
			return { ok: true, msg: '当前已离线，无需下线' };

		const user = info.user_name || username || '';
		const ip = info.online_ip || '';
		if (user == '' || ip == '')
			return { ok: false, msg: '未取到在线账号或 IP，无法下线' };

		const t = sprintf('%d', time());
		const unbind = '0';
		const sign = crypto.sha1(t + user + ip + unbind + t);

		const res = _get(CGI + '/rad_user_dm', [
			['ip', ip], ['username', user], ['time', t],
			['unbind', unbind], ['sign', sign], ['callback', 'cb']
		]);
		if (!res.ok)
			return { ok: false, msg: '下线请求失败: ' + res.err };

		const p = http.parse_jsonp(res.body);
		if (!p.ok)
			return { ok: false, msg: p.err };

		const v = p.data;
		if (v.error == 'ok' || v.error == null || v.error == '')
			return { ok: true, msg: '已下线 ' + ip };

		return { ok: false, msg: '下线失败: ' + error_zh(v.error) };
	}

	// 自助服务在线设备（:8800）：SSO 拿 Cookie，再解析「在线信息」表格
	//
	// 两种后端行为不一样：
	//   curl   —— 能拿到 Set-Cookie，但要再请求 /home
	//   uclient-fetch / wget —— 不给响应头，但会自动跟随 302，
	//                           SSO 的返回体本身就已经是 /home 页面
	// 所以先直接解析 SSO 的 body，解析不出再用 cookie 请求 /home。
	function devices(username, password) {
		if (!username || username == '')
			return { ok: false, err: '未配置账号' };

		const data = crypto.sso_data(username, password);
		const res = http.get(sso + '/site/sso?data=' + http.urlencode(data),
			{ ua: ua, timeout: timeout });
		if (!res.ok)
			return { ok: false, err: 'SSO 请求失败: ' + res.err };

		// 1) 后端跟随了重定向：body 就是 /home
		let rows = parse_device_table(res.body || '');
		if (length(rows) > 0)
			return { ok: true, rows: rows };

		// 2) 后端给了 Set-Cookie：带着会话再取一次 /home
		let sid = null;
		const ck = res.cookies || [];
		for (let i = 0; i < length(ck); i++) {
			const v = match(ck[i], /^PHPSESSID_8800=(.+)$/);
			if (v)
				sid = v[1];
		}
		if (!sid) {
			const m = match(res.body || '', /PHPSESSID_8800=([A-Za-z0-9]+)/);
			if (m)
				sid = m[1];
		}
		if (!sid)
			return { ok: false, err: 'SSO 未拿到会话（账号密码不对，或 :8800 不可达）' };

		const res2 = http.get(sso + '/home', {
			ua: ua, timeout: timeout,
			headers: { Cookie: 'PHPSESSID_8800=' + sid }
		});
		if (!res2.ok)
			return { ok: false, err: '读取在线信息失败: ' + res2.err };

		rows = parse_device_table(res2.body || '');
		if (length(rows) == 0)
			return { ok: false, err: '页面里没有解析到在线设备（表格结构变化或当前无会话）' };

		return { ok: true, rows: rows };
	}

	return {
		portal: portal, ac_id: ac_id, sso: sso,
		get_challenge: get_challenge,
		rad_user_info: rad_user_info,
		is_online: is_online,
		login: login,
		logout: logout,
		devices: devices,
	};
}

// 外网连通性探测：约 204 探测点，顺便识别门户劫持页
export function internet_ok(timeout, custom, iface) {
	const probes = [];

	if (custom && custom != '') {
		const parts = split(custom, /[ ,]+/);
		for (let i = 0; i < length(parts); i++)
			if (trim(parts[i]) != '')
				push(probes, trim(parts[i]));
	}

	if (length(probes) == 0) {
		push(probes, 'http://connect.rom.miui.com/generate_204');
		push(probes, 'http://captive.apple.com/hotspot-detect.html');
		push(probes, 'http://www.baidu.com/favicon.ico');
	}

	for (let i = 0; i < length(probes); i++) {
		const res = http.get(probes[i], { timeout: timeout || 4, ua: 'jlau-srun/1.0', interface: iface || '' });
		if (!res.ok || res.status < 200 || res.status >= 400)
			continue;

		const body = lc(res.body || '');
		if (index(body, '<html') >= 0 && (index(body, 'login') >= 0 || index(body, '认证') >= 0))
			continue;

		return true;
	}

	return false;
}
