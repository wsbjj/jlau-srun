# luci-app-jlau-srun · OpenWrt 25.12（apk）

吉林农业大学校园网（深澜 SRun）自动登录插件，**纯 ucode 实现**，面向 Phicomm K2P（MediaTek MT7621，ramips/mt7621）+ OpenWrt 25.12。

上一版是给 22.03/23.05 的 Lua 版（`../openwrt-plugin/`）。25.12 有三处硬变化，所以整份重写：

| 变化 | 22.03 时代 | 25.12 | 本插件怎么应对 |
|---|---|---|---|
| 包管理 | opkg + `.ipk` | **apk v3** + `.apk` | `scripts/build-apk.sh` 调 `apk mkpkg` 生成真包 |
| LuCI 后端 | Lua 控制器 + CBI | **ucode + JS**（Lua 已标记 deprecated，后续移除） | rpcd ucode 插件 + `view/*.js` |
| 运行时 | Lua 5.1 | **ucode**（`ucode` 引擎，ECMAScript 语法） | 全部逻辑改用 ucode |

## 一、装到 K2P

### 方式 A：本地 apk（不用编译）

```sh
cd openwrt-25
./scripts/build-apk.sh 1.0.0
./scripts/install-to-router.sh root@192.168.1.1 1.0.0
```

手工装：

```sh
scp dist/luci-app-jlau-srun_1.0.0-r1_noarch.apk root@192.168.1.1:/tmp/
ssh root@192.168.1.1
apk add --allow-untrusted /tmp/luci-app-jlau-srun_1.0.0-r1_noarch.apk
/etc/init.d/jlau-srun enable
/etc/init.d/jlau-srun start
```

> 25.12 用 apk，**没有 `opkg`**。自建包没签名，必须带 `--allow-untrusted`。

依赖：`ucode ucode-mod-fs ucode-mod-math ucode-mod-uci ucode-mod-log luci-base`，以及 **`curl`**（多网卡按接口绑定用；单网卡仍可走 `uclient-fetch`）。K2P 官方镜像自带前者，`curl` 由插件依赖自动装上。

### 方式 B：OpenWrt SDK 编译

```sh
cp -r openwrt-25 <openwrt>/package/jlau-srun
cd <openwrt>
make menuconfig     # LuCI → Applications → luci-app-jlau-srun
make package/luci-app-jlau-srun/compile V=s
```

## 二、配置

LuCI：**服务 → 校园网自动登录**，填学号 + 密码保存，守护自动重启。

或改 `/etc/config/jlau-srun`：

```
config jlau-srun 'main'
	option enabled '1'
	option username '20261794'
	option password '你的密码'
	option portal 'http://202.198.1.80'
	option ac_id '4'
	option interval '30'
```

文件权限 600，只有 root 可读。密码明文存 UCI——路由器上没有更实用的方案。

## 三、命令行

```sh
jlau-srun login [--json]     # 登录一次（自动发现全部网卡；--iface <名称/IP> 只操作一张）
jlau-srun logout             # 下线（全部网卡）
jlau-srun status [--json]    # 在线状态 + 外网连通（interfaces 字段给出每张网卡明细）
jlau-srun devices            # 自助服务 :8800 在线设备
jlau-srun probe              # 诊断门户 / challenge / HTTP 后端 / 加密自检
jlau-srun daemon             # 守护（init 脚本调它）
jlau-srun log [n]            # 最近日志
```

## 四、K2P 上的实现取舍

| 关注点 | 做法 |
|---|---|
| 加密库 | **不用** `ucode-mod-digest`。它是可选模块，基础镜像不保证有；MD5/SHA1/HMAC-MD5/XXTEA/换表 base64 全部在 `crypto.uc` 手写，只依赖 ucode 核心 + math。 |
| 位运算 | ucode 是真 64 位整数，`& \| ^ << >>` 原生可用。所有 32 位运算显式 `& 0xFFFFFFFF` 收敛，避免符号扩展。 |
| HTTP | 默认 `uclient-fetch`（base 自带）；可选 `wget` / `curl`。`JLAU_SRUN_HTTP_BACKEND` 可强制指定。多网卡时自动改用 `curl --interface <设备>` 绑定接口。 |
| 正则 | ucode 底层是 POSIX ERE：**没有 `\d \s \S`、没有惰性量词 `.*?`**。代码里全部换成 ERE 兼容写法，HTML 表格改成手写扫描器。 |
| 日志 | `/tmp/jlau-srun.log`（tmpfs，不磨损 flash）+ `logger` 进 syslog。 |
| 误判断网 | 连续 `offline_recheck` 次探测失败才登录；失败达 `max_fail` 后按 `retry_delay × n` 退避，上限 300 s。 |
| 重复认证 | 重连前先 `rad_user_info`，会话还在就跳过——避免撞「在线设备数超限」和密码错误次数锁定。 |

## 五、ucode 踩坑记录

这些是移植时真实卡住的地方，写下来省下一次重走：

1. **不能 `for (let x of arr)`** —— ucode 不支持 for-of，只能经典 for 循环。
2. **没有多返回值** —— `let a, b = f()` 不会解构成元组（`a` 会是 `null`），统一返回对象。
3. **`import` 只能在模块顶层** —— 想「动态加载」得用 `require(name, true)`。
4. **ARGV 不含脚本名** —— `ARGV[0]` 就是第一个参数，不是程序名。
5. **`math.max/min` 不存在** —— 模块只有 `floor/ceil/round/sqrt/...`，没有 max/min，自己写。
6. **字符串没有 `.format()`** —— 用 `sprintf()` 或模板串 `` `x ${y}` ``。
7. **没有 `strftime`** —— 用 `localtime()` 返回的对象自己拼时间戳。
8. **`fs.popen` 返回 `proc` 对象**，`p.read('all')` + `p.close()` 拿退出码。
9. **函数必须先定义后使用**（无提升）—— 工具函数要放在调用者前面，否则 `access to undeclared variable`。
10. **`-c` 编译模式不认 import/export** —— 语法探针要用「真的 import 一次」。

协议侧的两个老坑依旧存在（`crypto.uc` 里都有注释）：

1. **`s()` 用按位 OR 拼 32 位字，不是加法。** JS 是 `c0 | c1<<8 | c2<<16 | c3<<24`，charCode > 255（中文密码）时结果不同，用加法会让 `info` 解不出来。
2. **SHA1 长度域是 64 位大端**（MD5 才是小端）。写反了短消息也能对上，长消息必错。

## 六、自测

```sh
./tests/run_all.sh /usr/bin/ucode
```

四步：

1. **语法**：真的 import 三个模块 + CLI 跑一次 `help`；
2. **加密对拍**：`tools/verify_crypto.py` 以仓库根目录 `srun_login.py` 为参考，逐字节比对 MD5 / SHA1 / HMAC-MD5 / XXTEA / info / SSO（含中文用例）；
3. **端到端**：`tools/mock_portal.py` 起一个**真校验**的假门户——它真解 XXTEA、真算 chksum 和 HMAC-MD5、真验 `rad_user_dm` 签名，跑 login → status → devices → logout；
4. **后端矩阵**：同一套流程再用 `uclient-fetch` 后端跑一遍。

mock 门户会真的解密，所以链路里任何一处算法偏差都会让它回 `chksum_error` / `info_error`。

## 七、目录

```
openwrt-25/
├── Makefile                                    # OpenWrt SDK 包定义
├── root/
│   ├── etc/config/jlau-srun                    # UCI 默认配置（0600）
│   ├── etc/init.d/jlau-srun                    # procd 服务
│   ├── usr/bin/jlau-srun                       # CLI + 守护
│   ├── usr/libexec/jlau-srun/
│   │   ├── crypto.uc    # MD5/SHA1/HMAC-MD5/XXTEA/换表 base64
│   │   ├── http.uc      # 多后端 HTTP
│   │   └── client.uc    # 门户接口 + HTML 表格解析
│   └── usr/share/
│       ├── luci/menu.d/luci-app-jlau-srun.json
│       ├── rpcd/acl.d/luci-app-jlau-srun.json
│       └── rpcd/ucode/jlau-srun.uc             # ubus 对象 luci.jlau-srun
├── htdocs/luci-static/resources/view/jlau-srun/main.js   # LuCI 页面（JS）
├── scripts/
│   ├── build-apk.sh            # apk mkpkg 打包
│   ├── install-to-router.sh    # scp + apk add
│   └── fakeroot_idmap.c        # macOS 构建时把 uid 映射成 root（仅打包用）
├── tests/{run_all,mock_run}.sh
└── tools/{verify_crypto,mock_portal}.py
```

## 八、macOS 上打包的注意点

`apk mkpkg` 会读 `/etc/passwd` 把 uid 翻成用户名。macOS 没有 `fgetpwent_r`，apk-tools 退回 `getpwent()`，于是包内属主会写成构建机的普通用户（装到路由器上文件归 nobody）。

`scripts/fakeroot_idmap.c` 用 dyld `__interpose` 段把 `getpwent()/getgrent()` 换掉，返回一条 uid 为当前用户的 `root` 记录。注意 **macOS 是 two-level namespace，光 `DYLD_INSERT_LIBRARIES` 不够**（加 `DYLD_FORCE_FLAT_NAMESPACE` 也不行），必须走 interpose 段。构建脚本自动处理，Linux 上会跳过。
