#!/usr/bin/env ucode
// SPDX-License-Identifier: MIT
//
// jlau-srun / rpcd.uc
// LuCI 通过 ubus 对象 luci.jlau-srun 调用这些方法（OpenWrt 25.12 的 ucode rpcd 方式）。
// 返回码约定：0 = 成功，非 0 = 失败，第二个返回值是错误信息。

'use strict';

import * as fs from 'fs';
import * as uci from 'uci';

const PROG = '/usr/bin/jlau-srun';
const STATE = '/var/run/jlau-srun.state';
const LOG = '/tmp/jlau-srun.log';

function run(extra) {
	const p = fs.popen(`${PROG} ${extra} 2>&1`, 'r');
	if (!p)
		return { code: 1, out: '执行失败' };

	const out = p.read('all') || '';
	const code = p.close();
	return { code: code || 0, out: out };
}

function tail(n) {
	if (!fs.access(LOG))
		return [];

	const lines = split(fs.readfile(LOG), '\n');
	const out = [];
	const start = (length(lines) > n) ? (length(lines) - n) : 0;

	for (let i = start; i < length(lines); i++)
		if (lines[i] != '')
			push(out, lines[i]);

	return out;
}

const methods = {
	status: {
		call: function() {
			const r = run('status --json');
			const st = json(r.out) || {};

			if (fs.access(STATE)) {
				const s = json(fs.readfile(STATE));
				if (s && s.at)
					st.last_attempt = s.at;
			}

			return { code: r.code, status: st };
		}
	},

	login: {
		call: function() {
			const r = run('login --json');
			return { code: r.code, output: trim(r.out) };
		}
	},

	logout: {
		call: function() {
			const r = run('logout');
			return { code: r.code, output: trim(r.out) };
		}
	},

	devices: {
		call: function() {
			const r = run('devices');
			return { code: r.code, output: trim(r.out) };
		}
	},

	log: {
		args: { lines: 50 },
		call: function(req) {
			const n = int(req.args.lines) || 50;
			return { code: 0, lines: tail(n) };
		}
	},

	/** 保存配置（LuCI 表单走 UCI，这里给脚本/命令行用） */
	save: {
		args: { username: '', password: '', portal: '', ac_id: '', interval: '' },
		call: function(req) {
			const ctx = uci.cursor();
			const a = req.args;

			if (a.username != null && a.username != '')
				ctx.set('jlau-srun', 'main', 'username', a.username);
			if (a.password != null && a.password != '')
				ctx.set('jlau-srun', 'main', 'password', a.password);
			if (a.portal)
				ctx.set('jlau-srun', 'main', 'portal', a.portal);
			if (a.ac_id)
				ctx.set('jlau-srun', 'main', 'ac_id', a.ac_id);
			if (a.interval)
				ctx.set('jlau-srun', 'main', 'interval', a.interval);

			ctx.commit('jlau-srun');
			ctx.unload();

			return { code: 0, output: '已保存' };
		}
	}
};

return { 'luci.jlau-srun': methods };
