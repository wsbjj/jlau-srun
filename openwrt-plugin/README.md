# luci-app-jlau-srun · OpenWrt 插件

吉林农业大学校园网（深澜 SRun）自动登录插件，**纯 Lua 实现**，适配 Phicomm K2P（MediaTek MT7621，OpenWrt 22.03 / LuCI Master）这类低配路由器：

- 不用 `luasocket`、不用 `openssl`、不用 `curl`：默认走 OpenWrt 自带的 `uclient-fetch`，有 `luasocket` 时自动优先用它（省进程开销）。
- XXTEA / MD5 / HMAC-MD5 / SHA1 / 深澜换表 base64 全部用 Lua 5.1 算术模拟实现，**没有 `bit` 库依赖**（22.03 的 lua 包不再保证带 `bit32`）。
- 单个登录请求在 K2P 上 < 50 ms，常驻内存约 1.5 MB。
- 断网自动重连；**重连前先查 AAA 会话表**，会话还在就不重复认证，避免撞「在线设备数超限」和密码错误次数限制。
- **多网卡**：自动发现所有带 IPv4 的上行接口（ubus / ip / ifconfig 回退），每张接口通过 `curl --interface` 分别检测、登录、下线；`status --json` 附带 `interfaces` 明细，`--iface wan` 可只操作指定接口。

## 一、装到 K2P

### 方式 A：本地 ipk（推荐，不用编译）

```bash
cd openwrt-plugin
./scripts/build-ipk.sh 1.0.0          # 产物 dist/luci-app-jlau-srun_1.0.0_all.ipk
./scripts/install-to-router.sh root@192.168.1.1 1.0.0
```

手工装也行：

```bash
scp dist/luci-app-jlau-srun_1.0.0_all.ipk root@192.168.1.1:/tmp/
ssh root@192.168.1.1
opkg install /tmp/luci-app-jlau-srun_1.0.0_all.ipk
/etc/init.d/jlau-srun enable
/etc/init.d/jlau-srun start
```

依赖：`lua`、`luci-base`、`uclient-fetch`（base 自带）和 `curl`（多网卡绑定接口用；单网卡也仍优先走 `uclient-fetch`）。

### 方式 B：作为 OpenWrt 包编译

```bash
cp -r openwrt-plugin <openwrt>/package/jlau-srun
cd <openwrt>
make menuconfig     # LuCI → Applications → luci-app-jlau-srun
make package/luci-app-jlau-srun/compile V=s
```

## 二、配置

LuCI 里：**服务 → 校园网自动登录**，填学号 + 密码，保存即自动重启守护。

或者直接改 `/etc/config/jlau-srun`：

```
config jlau-srun 'main'
	option enabled '1'
	option username '20261794'
	option password '你的密码'
	option portal 'http://202.198.1.80'
	option ac_id '4'
	option interval '30'
```

`/etc/config/jlau-srun` 权限是 600（只有 root 可读），密码以明文存放——这是路由器上唯一现实的做法；不想明文就把整段配置换成权限更严的 UCI 分区或外部文件。

## 三、命令行

```bash
jlau-srun login            # 登录一次（全部发现到的网卡）
jlau-srun logout           # 下线（全部网卡）
jlau-srun status           # 在线状态 + 外网连通（按网卡分组）
jlau-srun status --json    # 给 LuCI / 脚本用（顶层兼容旧字段，interfaces 给各网卡明细）
jlau-srun login --iface wan  # 只操作指定网卡（名称或 IP）
jlau-srun probe            # 诊断：门户、本机 IP、challenge、HTTP 后端
jlau-srun devices          # 自助服务 :8800 在线设备表
jlau-srun daemon           # 守护（init 脚本调它）
jlau-srun log 50           # 看最近日志
```

`/etc/init.d/jlau-srun {start|stop|restart|enable|disable}`。

## 四、K2P 上的实现取舍

| 关注点 | 做法 |
|---|---|
| 位运算 | Lua 5.1 没有位运算，OpenWrt 22.03 的 lua 也不保证带 `bit32`。这里用 4bit 查表 + 算术移位模拟 32 位运算，XXTEA 每轮约 20 次表查。 |
| HTTP | 依次探测 `luasocket` → `uclient-fetch` → `wget` → `curl`。`JLAU_SRUN_HTTP_BACKEND` 可强制指定。 |
| 日志 | 写 `/tmp/jlau-srun.log`（tmpfs，不磨损 flash）+ `logger` 进 syslog。 |
| 内存 | 不 require LuCI，CLI 路径只加载 6 个模块。 |
| 误判 | 连续 `offline_recheck` 次探测失败才发起登录；失败达 `max_fail` 后按 `retry_delay × n` 退避，上限 300 s。 |
| 重复认证 | 重连前先 `rad_user_info`，会话还在就跳过，避免挤占设备配额。 |

## 五、协议要点

与仓库根目录 `docs/TECHNICAL.md` 一致，也与门户 `jquery.srun.portal.js` 逐字节对齐：

```
challenge = GET /cgi-bin/get_challenge?username=&ip=
hmd5      = HMAC-MD5(key=challenge, msg=password)
info      = "{SRBX1}" + srun_base64(XXTEA(JSON, challenge))
chksum    = SHA1(challenge+user + challenge+hmd5 + challenge+ac_id
                 + challenge+ip + challenge+"200" + challenge+"1" + challenge+info)
login     = GET /cgi-bin/srun_portal?action=login&...&callback=cb
logout    = GET /cgi-bin/rad_user_dm（门户 logout 对在线计费会话会回 login_error）
```

两个容易踩的点，代码里都已处理：

1. **`s()` 的拼装用按位 OR，不是加法。** JS 是 `c0 | c1<<8 | c2<<16 | c3<<24`，charCode > 255（中文）时与加法结果不同，直接用加法会让 `info` 解不出来。
2. **SHA1 的长度域是 64 位大端**（MD5 是小端），写反了短消息也能对上、长消息必错。

## 六、自测

```bash
./tests/run_all.sh /usr/bin/lua
```

四步：

1. 全部 Lua 文件语法检查；
2. **加密原语对拍**：`tools/verify_crypto.py` 用仓库根目录 `srun_login.py` 作为参考实现，逐字节比对 MD5 / SHA1 / HMAC-MD5 / XXTEA / info 串；
3. 单元测试（JSON、UCI 解析）；
4. `tools/mock_portal.py` 起一个**按协议真校验**的假门户（验 chksum、解 info、查 HMAC-MD5），跑 login → status → logout → devices 全链路。

mock 门户会真的解 XXTEA，所以链路里任何一处算法偏差都会让它报 `chksum_error` / `info_error`。

## 七、目录

```
openwrt-plugin/
├── Makefile                                   # OpenWrt 包定义
├── files/
│   ├── etc/config/jlau-srun                   # UCI 默认配置
│   ├── etc/init.d/jlau-srun                   # procd 服务
│   ├── usr/bin/jlau-srun                      # CLI 入口
│   ├── usr/lib/lua/jlau-srun/
│   │   ├── core.lua      # MD5/SHA1/HMAC-MD5/XXTEA/换表 base64
│   │   ├── client.lua    # 门户接口
│   │   ├── http.lua      # 多后端 HTTP
│   │   ├── config.lua    # UCI 解析
│   │   ├── json.lua      # 极简 JSON
│   │   └── log.lua       # 日志
│   ├── usr/lib/lua/luci/controller/jlau-srun.lua
│   ├── usr/lib/lua/luci/model/cbi/jlau-srun/main.lua
│   └── usr/share/rpcd/acl.d/luci-app-jlau-srun.json
├── scripts/{build-ipk,install-to-router}.sh
├── tests/{run_all,mock_run}.sh + lua_smoke.lua
└── tools/{verify_crypto,mock_portal}.py
```
