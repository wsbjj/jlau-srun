#!/usr/bin/env ucode
// SPDX-License-Identifier: MIT
//
// jlau-srun / net.uc
// 多网卡发现：列出带 IPv4 地址的可用上行接口（名称 + IP）。
//
// 优先级：ubus network.interface dump → ip -4 -o addr show → ifconfig -a。
// 过滤回环、链路本地、隧道与虚拟网桥；同接口多地址只取第一个。

'use strict';

import * as fs from 'fs';

const VIRTUAL_PREFIXES = [
	'lo', 'docker', 'veth', 'virbr', 'vmnet', 'vboxnet', 'tun', 'tap', 'utun',
	'awdl', 'llw', 'anpi', 'gif', 'stf', 'bridge', 'vmenet', 'pktap', 'ap',
	'nan', 'tailscale', 'zt', 'wg', 'dummy', 'cni', 'flannel', 'kube', 'podman'
];

export function is_virtual_name(name) {
	name = '' + (name || '');
	if (name == 'br0' || substr(name, 0, 3) == 'br-' || substr(name, 0, 4) == 'br0.')
		return true;

	for (let i = 0; i < length(VIRTUAL_PREFIXES); i++) {
		const p = VIRTUAL_PREFIXES[i];
		if (substr(name, 0, length(p)) == p)
			return true;
	}
	return false;
}

export function is_usable_ip(ip) {
	const m = match('' + (ip || ''), /^([0-9]+)\.([0-9]+)\./);
	if (!m)
		return false;

	const a = int(m[1]), b = int(m[2]);
	if (a == 127 || a == 0 || a >= 224)
		return false;
	if (a == 169 && b == 254)
		return false;
	return true;
}

function add_unique(list, seen, name, ip) {
	name = '' + (name || '');
	ip = '' + (ip || '');
	if (name == '' || ip == '' || seen[name])
		return;
	if (!is_usable_ip(ip) || is_virtual_name(name))
		return;
	seen[name] = true;
	push(list, { name: name, ip: ip });
}

function popen_read(cmd) {
	const p = fs.popen(cmd, 'r');
	if (!p)
		return '';
	const out = p.read('all') || '';
	p.close();
	return out;
}

function from_ubus() {
	const text = popen_read('ubus call network.interface dump 2>/dev/null');
	if (text == '')
		return [];

	const root = json(text);
	if (type(root) != 'object' || type(root['interface']) != 'array')
		return [];

	const out = [], seen = {};
	const ifaces = root['interface'];
	for (let i = 0; i < length(ifaces); i++) {
		const iface = ifaces[i];
		if (type(iface) != 'object' || iface.up == false)
			continue;

		let dev = iface['l3_device'];
		if (!dev)
			dev = iface['device'];

		const addrs = iface['ipv4-address'];
		if (type(addrs) != 'array')
			continue;

		for (let j = 0; j < length(addrs); j++) {
			const a = addrs[j];
			const ip = (type(a) == 'object' && a['address']) ? a['address'] : '';
			if (ip != '') {
				add_unique(out, seen, dev, ip);
				break;
			}
		}
	}
	return out;
}

function from_ip_cmd() {
	const text = popen_read('ip -4 -o addr show 2>/dev/null');
	if (text == '')
		return [];

	const out = [], seen = {};
	const lines = split(text, '\n');
	for (let i = 0; i < length(lines); i++) {
		const m = match(lines[i], /^[ \t]*[0-9]+:[ \t]*([^ \t:@]+)@?[^:]*:[ \t]+(.*)$/);
		if (!m)
			continue;
		const ipm = match(m[2], /inet[ \t]+([0-9.]+)\//);
		if (ipm)
			add_unique(out, seen, m[1], ipm[1]);
	}
	return out;
}

function from_ifconfig() {
	const text = popen_read('ifconfig -a 2>/dev/null');
	if (text == '')
		return [];

	const out = [], seen = {};
	const lines = split(text, '\n');
	let cur = '';
	for (let i = 0; i < length(lines); i++) {
		const line = lines[i];
		if (match(line, /^[^ \t]/)) {
			const nm = match(line, /^([^ \t:]+)/);
			cur = nm ? nm[1] : '';
			continue;
		}
		if (cur == '')
			continue;

		let ipm = match(line, /inet[ \t]+addr:([0-9.]+)/);
		if (!ipm)
			ipm = match(line, /inet[ \t]+([0-9.]+)/);
		if (ipm)
			add_unique(out, seen, cur, ipm[1]);
	}
	return out;
}

export function list() {
	let items = from_ubus();
	if (length(items) == 0)
		items = from_ip_cmd();
	if (length(items) == 0)
		items = from_ifconfig();

	// 插入排序，按接口名稳定输出
	for (let i = 1; i < length(items); i++) {
		const cur = items[i];
		let j = i - 1;
		while (j >= 0 && items[j].name > cur.name) {
			items[j + 1] = items[j];
			j--;
		}
		items[j + 1] = cur;
	}
	return items;
}

export function portal_is_loopback(portal) {
	const m = match('' + (portal || ''), /^https?:\/\/([^\/:]+)/);
	if (!m)
		return false;
	const host = lc(m[1]);
	return host == 'localhost' || host == '::1' || host == '0.0.0.0'
		|| substr(host, 0, 4) == '127.';
}
