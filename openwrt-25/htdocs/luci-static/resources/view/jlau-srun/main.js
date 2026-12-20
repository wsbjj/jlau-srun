'use strict';
'require view';
'require form';
'require uci';
'require rpc';
'require ui';
'require poll';

// rpcd 里注册的 ubus 对象（见 /usr/share/rpcd/ucode/jlau-srun.uc）
const callStatus  = rpc.declare({ object: 'luci.jlau-srun', method: 'status', expect: {} });
const callLogin   = rpc.declare({ object: 'luci.jlau-srun', method: 'login', expect: {} });
const callLogout  = rpc.declare({ object: 'luci.jlau-srun', method: 'logout', expect: {} });
const callDevices = rpc.declare({ object: 'luci.jlau-srun', method: 'devices', expect: {} });
const callLog     = rpc.declare({ object: 'luci.jlau-srun', method: 'log', params: [ 'lines' ], expect: {} });

/* 状态刷新回调由 renderStatus() 注册，操作按钮点完复用它 */
let refreshStatus = () => {};

function fmtBytes(n) {
	n = +n || 0;
	const units = [ 'B', 'KB', 'MB', 'GB', 'TB' ];
	let i = 0;
	while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
	return '%.2f %s'.format(n, units[i]);
}

function esc(s) {
	return String(s == null ? '' : s).replace(/[&<>"]/g, (c) => ({
		'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'
	})[c]);
}

return view.extend({
	load: function() {
		return Promise.all([
			uci.load('jlau-srun'),
			callStatus().catch(() => ({}))
		]);
	},

	/** 状态卡片：每次 poll 刷新 innerHTML */
	renderStatus: function() {
		const box = E('div', { 'class': 'cbi-section', 'id': 'jlau-status-box' },
			E('em', {}, _('正在读取状态…')));

		const refresh = () => {
			callStatus().then((r) => {
				const st = (r && r.status) || {};
				const online = !!st.online;
				const net = !!st.internet;

				const rows = [
					E('span', { 'style': 'font-size:1.1em;font-weight:bold;color:' + (online ? 'green' : 'red') },
						online ? _('已登录') : _('未登录')),
					E('span', {}, '  ·  '),
					E('span', {}, _('外网') + '：'),
					E('strong', { 'style': 'color:' + (net ? 'green' : 'red') },
						net ? _('通') : _('不通'))
				];

				if (online) {
					rows.push(E('br'));
					rows.push(E('span', {}, _('账号') + '：' + esc(st.user)));
					rows.push(E('span', {}, '  ·  IP：' + esc(st.ip)));
					rows.push(E('br'));
					rows.push(E('span', {}, _('套餐') + '：' + esc(st.product || '-')));
					rows.push(E('span', {}, '  ·  ' + _('本次流量') + '：↓' +
						fmtBytes(st.bytes_in) + ' ↑' + fmtBytes(st.bytes_out)));
				}

				const ifaces = st.interfaces || [];
				for (let i = 0; i < ifaces.length; i++) {
					const it = ifaces[i];
					rows.push(E('br'));
					rows.push(E('span', { 'style': 'font-weight:bold' },
						esc(it['interface'] || _('默认路由')) + (it.local_ip ? ' · ' + esc(it.local_ip) : '')));
					rows.push(E('span', {}, '  ·  ' + (it.online ? _('在线') : _('未登录')) +
						'  ·  ' + _('外网') + '：' + (it.internet ? _('通') : _('不通'))));
				}

				box.innerHTML = '';
				box.appendChild(E('div', {}, rows));
			}).catch(() => {});
		};

		refreshStatus = refresh;
		refresh();
		poll.add(refresh, 10);

		return box;
	},

	renderActions: function() {
		const result = E('span', { 'style': 'margin-left:1em' }, '');

		const act = (fn, label) => E('button', {
			'class': 'cbi-button cbi-button-apply',
			'click': function(ev) {
				ev.preventDefault();
				result.textContent = label + '…';

				fn().then((r) => {
					result.textContent = (r && r.output) ? r.output : '';
					refreshStatus();
				}).catch((e) => {
					result.textContent = String(e);
				});
			}
		}, label);

		return E('div', { 'class': 'cbi-section' }, [
			E('h3', {}, _('操作')),
			E('div', {}, [
				act(() => callLogin(), _('立即登录')),
				' ',
				act(() => callLogout(), _('下线')),
				result
			])
		]);
	},

	renderDevices: function() {
		const box = E('pre', { 'style': 'white-space:pre-wrap;max-height:16em;overflow:auto' },
			_('点击刷新读取…'));

		const btn = E('button', {
			'class': 'cbi-button',
			'click': function(ev) {
				ev.preventDefault();
				box.textContent = '…';
				callDevices().then((r) => {
					box.textContent = (r && r.output) ? r.output : '';
				}).catch((e) => { box.textContent = String(e); });
			}
		}, _('读取在线设备'));

		return E('div', { 'class': 'cbi-section' }, [
			E('h3', {}, _('在线设备')),
			E('p', {}, btn),
			box
		]);
	},

	renderLog: function() {
		const box = E('pre', {
			'style': 'white-space:pre-wrap;max-height:16em;overflow:auto;font-size:90%'
		}, '');

		const refresh = () => {
			callLog(50).then((r) => {
				box.textContent = (r && r.lines && r.lines.length) ? r.lines.join('\n') : _('暂无日志');
			}).catch(() => {});
		};

		refresh();
		poll.add(refresh, 15);

		return E('div', { 'class': 'cbi-section' }, [
			E('h3', {}, _('最近日志')),
			box
		]);
	},

	render: function() {
		let m, s, o;

		m = new form.Map('jlau-srun', _('校园网自动登录'),
			_('吉林农业大学深澜 SRun 认证客户端。守护进程检测到断网后自动重新登录；重连前会先确认 AAA 会话是否仍在线，避免挤占设备配额。'));

		// ------------------------------------------------ 账号
		s = m.section(form.TypedSection, 'jlau-srun', _('账号'));
		s.anonymous = true;
		s.addremove = false;

		o = s.option(form.Flag, 'enabled', _('启用'));
		o.default = '1';
		o.rmempty = false;

		o = s.option(form.Value, 'username', _('学号'));
		o.rmempty = false;
		o.placeholder = '20261794';

		o = s.option(form.Value, 'password', _('密码'));
		o.password = true;
		o.rmempty = false;

		o = s.option(form.Value, 'domain', _('账号域后缀'),
			_('部分部署要求 user@domain 形式，留空则不拼接。'));

		// ------------------------------------------------ 门户
		s = m.section(form.TypedSection, 'jlau-srun', _('门户'));
		s.anonymous = true;
		s.addremove = false;

		o = s.option(form.Value, 'portal', _('门户地址'));
		o.default = 'http://202.198.1.80';
		o.rmempty = false;

		o = s.option(form.Value, 'ac_id', _('接入点 ac_id'));
		o.default = '4';
		o.datatype = 'uinteger';
		o.rmempty = false;

		o = s.option(form.Value, 'sso', _('自助服务地址'),
			_('留空则按门户主机 :8800 推导，用于查看在线设备。'));
		o.placeholder = 'http://202.198.1.80:8800';

		// ------------------------------------------------ 守护
		s = m.section(form.TypedSection, 'jlau-srun', _('守护参数'));
		s.anonymous = true;
		s.addremove = false;

		o = s.option(form.Value, 'interval', _('检测间隔（秒）'));
		o.default = '30';
		o.datatype = 'range(5,3600)';

		o = s.option(form.Value, 'retry_delay', _('重试退避（秒）'));
		o.default = '10';
		o.datatype = 'range(3,600)';

		o = s.option(form.Value, 'max_fail', _('失败上限'),
			_('连续失败达到该次数后，退避时间按 重试退避 × 次数 递增，最多 300 秒。'));
		o.default = '5';
		o.datatype = 'range(1,100)';

		o = s.option(form.Value, 'offline_recheck', _('断网确认次数'),
			_('连续检测到断网多少次才发起登录，避免误判。'));
		o.default = '3';
		o.datatype = 'range(1,20)';

		o = s.option(form.Value, 'probe_url', _('自定义探测地址'),
			_('留空使用内置的 204 探测点；校园网拦截特殊时可填一个能连通的外网地址。'));

		o = s.option(form.ListValue, 'log_level', _('日志级别'));
		o.value('debug', 'debug');
		o.value('info', 'info');
		o.value('warn', 'warn');
		o.value('error', 'error');
		o.default = 'info';

		const formEl = m.render();

		return E('div', {}, [
			this.renderStatus(),
			formEl,
			this.renderActions(),
			this.renderDevices(),
			this.renderLog()
		]);
	}
});
