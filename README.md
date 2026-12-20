# 吉林农业大学校园网自动登录

> [!IMPORTANT]
> **免责声明**  
> 本项目仅供学习交流使用，请勿用于商业用途。使用本工具产生的一切后果由使用者自行承担。  
> 请遵守学校相关网络使用规定，合理使用校园网络资源。  
> OpenWrt 插件以 root 身份常驻，密码明文存放在 `/etc/config/jlau-srun`（权限 600）；刷机、装包、改固件的风险由使用者自担，建议先备份原厂固件。

<p align="center">
  <strong>开箱即用的校园网自动登录工具</strong><br>
  零依赖 Python 客户端 + 原生托盘应用 + OpenWrt 路由插件
</p>

<p align="center">
  <a href="https://github.com/wsbjj/jlau-srun/releases"><img src="https://img.shields.io/github/v/release/wsbjj/jlau-srun?style=flat-square" alt="Release"></a>
  <a href="https://github.com/wsbjj/jlau-srun/actions"><img src="https://img.shields.io/github/actions/workflow/status/wsbjj/jlau-srun/build.yml?style=flat-square" alt="Build Status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/wsbjj/jlau-srun?style=flat-square" alt="License"></a>
</p>

---

## ✨ 特性

- 🚀 **开箱即用** - 配置账号密码即可使用
- 💻 **跨平台支持** - macOS / Linux / Windows
- 🎯 **自动重连** - 断网自动检测并重新登录
- 📦 **零依赖** - Python 客户端无需安装额外依赖
- 🖥️ **原生托盘** - Rust 编写的系统托盘应用
- 📱 **在线设备** - 自助服务「在线信息」免验证码登录，列出每台设备的上线时间 / MAC / IP
- 🖧 **多网卡** - 自动发现所有可用 IPv4 网卡，逐张检测 / 登录 / 下线；菜单里按网卡查看状态、单独操作
- 🎛️ **网卡账号** - 菜单「网卡账号」逐张网卡设置独立账号，或设为「免费区域（免登录）」；原生输入框，保存即生效
- ⚡ **开机自启** - 支持系统服务自动启动
- 🔄 **一键自动更新（macOS）** - 「检查更新」自动下载 DMG、退出旧版、替换应用并重启，无需手动退出或重授权
- 🛰️ **路由插件** - OpenWrt 22.03/23.05（Lua）与 25.12（ucode）LuCI 插件，把登录交给常开的路由器

---

## 📦 下载

从 [Releases](https://github.com/wsbjj/jlau-srun/releases/latest) 页面下载适合你系统的版本：

| 平台 | 文件 | 说明 |
|------|------|------|
| **macOS** (Apple Silicon) | `JLAU校园网-1.1.2.dmg` | 双击安装，拖入 Applications |
| **Windows** (x64) | `JLAU校园网-1.1.2-windows-x64.exe` | 直接运行 |
| **Linux** (x64) | `JLAU校园网-1.1.2-linux-x64.tar.gz` | 解压后运行 |

> 💡 所有版本都包含托盘应用。如果只需要 Python 脚本，可以直接下载本仓库的 `srun_login.py` 文件。  
> 🛰️ OpenWrt 插件不打进 Release，用仓库里的脚本在本地打包 `ipk` / `apk`，见[「路由器插件（OpenWrt）」](#-路由器插件openwrt)。

---

## 🚀 快速开始

### 方法一：使用托盘应用（推荐）

#### macOS

1. 下载并打开 `JLAU校园网-1.1.2.dmg`
2. 将应用拖入 `Applications` 文件夹
3. 首次打开需要在「系统设置 → 隐私与安全性」中允许
4. 点击菜单栏图标，按照下方「配置账号」说明填写

#### Windows

1. 下载 `JLAU校园网-1.1.2-windows-x64.exe`
2. 双击运行（Windows Defender 可能提示，选择「仍要运行」）
3. 右键系统托盘图标，按照下方「配置账号」说明填写

#### Linux

```bash
# 解压
tar -xzf JLAU校园网-1.1.2-linux-x64.tar.gz
cd JLAU校园网-linux-x64

# 配置账号（按照下方「配置账号」说明）
nano config.json

# 运行
./jlau-srun-menubar
```

### 托盘应用界面

<p align="center">
  <img src="docs/images/menubar-app.png" width="400" alt="托盘应用界面">
</p>

**功能说明：**
- 📝 **未配置** - 首次使用时提示配置账号，点击「网卡账号」或「打开配置文件」进行配置
- 🔑 **立即登录** - 手动触发登录（配置完成后可用）
- 🔍 **立即检测** - 检测当前网络连接状态
- 📡 **下线** - 退出登录，断开校园网
- 🖥️ **在线设备（N 台）** - 自助服务「在线信息」里的全部在线会话，每行显示 `IP · 上线时间 · MAC`；子菜单里的「刷新设备」立即重查
- 🖧 **顶部横向网卡选择** - 菜单顶部一条分段选择器（如 `en0 在线 | en1 离线`），点一下切换当前网卡；下方状态、套餐、会话和「立即登录 / 下线」都跟着当前网卡走，多网卡时另有「全部网卡」批量操作
- 🌐 **自助服务平台** - 在浏览器打开门户自助服务（`:8800`），自动带上 SSO 参数，免一次验证码登录
- 🎛️ **网卡账号** - 自动列出发现的网卡（`en0 · 10.7.x.x`、`wlx...`）。每张网卡子菜单显示当前账号，可「设置账号…」（弹原生输入框填账号/密码）、勾选「自动登录」或「免费区域（免登录）」、或「清除独立配置（用默认账号）」；保存即生效并触发检测，不用先知道网卡名
- ⚙️ **设置** - 检测间隔、断网自动登录开关
- 📄 **打开配置文件** - 直接用文本编辑器打开 `config.json`
- 📋 **打开日志** - 查看详细运行日志

---

## ⚙️ 配置账号（重要）

### 配置文件位置

应用会自动在以下位置查找或创建 `config.json`：

- **macOS**: `~/.config/jlau-srun/config.json` 或应用同目录
- **Linux**: `~/.config/jlau-srun/config.json` 或应用同目录
- **Windows**: `%APPDATA%\jlau-srun\config.json` 或应用同目录

### 配置文件示例

<p align="center">
  <img src="docs/images/config-example.png" width="700" alt="配置文件示例">
</p>

### 详细配置说明

打开 `config.json` 文件，你会看到以下内容：

```json
{
  "portal": "http://202.198.1.80",
  "ac_id": "4",
  "user": "",
  "password": "",
  "interval": 60,
  "hmd5_mode": "",
  "selfservice": "",
  "auto_login": true
}
```

### 📝 必填项（必须修改）

#### 1. `user` - 校园网账号

**填写内容：** 你的学号或工号

```json
"user": "2021001234"
```

- ✅ **正确示例**: `"2021001234"`（你的学号）
- ❌ **错误示例**: `""`（空字符串）、`"user"`（示例文字）

> 💡 **提示**: 就是你平时登录校园网时输入的账号

#### 2. `password` - 校园网密码

**填写内容：** 你的校园网登录密码

```json
"password": "your_password_here"
```

- ✅ **正确示例**: `"MyP@ssw0rd123"`（你的实际密码）
- ❌ **错误示例**: `""`（空字符串）、`"password"`（示例文字）

> 💡 **提示**: 密码会保存在本地配置文件中，请注意文件权限安全

### 🔧 可选项（通常不需要修改）

#### 3. `portal` - 认证服务器地址

**默认值**: `"http://202.198.1.80"`

**说明**: 吉林农业大学校园网认证服务器地址，**一般不需要修改**

#### 4. `ac_id` - 接入点 ID

**默认值**: `"4"`

**说明**: 本校 WiFi 的接入点标识，**固定为 "4"，不要修改**

#### 5. `interval` - 检测间隔

**默认值**: `60`（单位：秒）

**说明**: 每隔多少秒检测一次网络状态，断网时自动重连

- 推荐范围: `30` ~ `300` 秒
- 设置过小会频繁检测，消耗资源
- 设置过大会导致断网后长时间无法自动重连

```json
"interval": 60    // 每 60 秒检测一次
```

#### 6. `hmd5_mode` - 加密模式

**默认值**: `""`（空字符串）

**说明**: 加密模式参数，**保持为空字符串即可**

#### 7. `auto_login` - 自动登录

**默认值**: `true`

**说明**: 启动后是否自动登录

- `true`: 启动后自动登录（推荐）
- `false`: 启动后需要手动点击「立即登录」

```json
"auto_login": true    // 自动登录
```

#### 8. `selfservice` - 自助服务平台地址

**默认值**: `""`（留空自动推导为 `portal` 同主机 `:8800`）

**说明**: 「在线设备」「自助服务平台」菜单访问的地址。只有学校换了端口才需要改。

```json
"selfservice": "http://202.198.1.80:8800"
```

#### 9. `interface_accounts` - 按网卡单独配置账号（可选）

**默认值**: 不配置（所有网卡共用全局 `user` / `password`）

**说明**: 多网卡想登录不同账号，或某张网卡处于免费区域时使用。key 是网卡名（如 `wlx500ff580eaa0`）或 IPv4；条目账号留空回退全局账号。托盘菜单「网卡账号」会自动列出网卡并写入这些条目，一般不用手写。

```json
"interface_accounts": {
  "wlx500ff580eaa0": { "user": "20261794", "password": "密码A" },
  "wlx00e62010817f": { "mode": "free" }
}
```

- `mode: "free"`：免费区域，免登录——只检测外网连通性，不发起认证；账号不填或填了都不影响
- 外网本来就通（例如未认证的免费区域）时，任何模式都直接判在线，不会登录
- 只对托盘应用和 Python 脚本生效；OpenWrt 插件仍使用 LuCI 里的单个账号

### ✅ 完整配置示例

假设你的学号是 `2021001234`，密码是 `MyPassword123`，完整配置应该是：

```json
{
  "portal": "http://202.198.1.80",
  "ac_id": "4",
  "user": "2021001234",
  "password": "MyPassword123",
  "interval": 60,
  "hmd5_mode": "",
  "auto_login": true
}
```

### 🎯 快速配置三步走

1. **打开配置**: 点击托盘图标 → 「网卡账号」→ 选某张网卡 → 「设置账号…」（或「打开配置文件」）
2. **填写账号密码**: 按网卡分别填写；免费区域的网卡选「免费区域（免登录）」即可，不用填账号
3. **保存并生效**: 菜单里设置完立即生效并触发检测；手动改文件则重启应用或点「立即登录」

---

## 🚀 方法二：使用 Python 脚本

如果你不需要托盘应用，只想用命令行脚本：

### 1. 下载脚本

```bash
# 克隆仓库
git clone https://github.com/wsbjj/jlau-srun.git
cd jlau-srun

# 或直接下载脚本文件
curl -O https://raw.githubusercontent.com/wsbjj/jlau-srun/main/srun_login.py
```

### 2. 创建配置文件

```bash
# 复制配置模板
cp config.example.json config.json

# 编辑配置（填写你的账号密码）
nano config.json   # 或用你喜欢的编辑器
```

按照上方「配置账号」说明填写 `user` 和 `password`。

### 3. 运行

```bash
# 直接运行（前台）
python3 srun_login.py

# 后台运行
nohup python3 srun_login.py > srun.log 2>&1 &
```

多网卡说明：`python3 srun_login.py login / status / logout / daemon` 默认自动发现所有可用
IPv4 网卡并分别绑定（Linux `SO_BINDTODEVICE`、macOS `IP_BOUND_IF`、Windows 绑定源 IP），
只操作某张网卡可加 `--iface en0` 或 `--iface 10.7.131.216`。门户地址为 HTTPS 时回退默认路由单网卡。
Python 同样识别 `config.json` 里的 `interface_accounts`（按网卡名/IP 覆盖账号；`"mode": "free"` 为免费区域免登录）。

### 4. 设置开机自启（可选）

**macOS:**

```bash
cd deploy
bash install_macos.sh
```

**Linux (systemd):**

```bash
# 编辑 deploy/jlau-srun.service，修改路径
sudo cp deploy/jlau-srun.service /etc/systemd/system/
sudo systemctl enable jlau-srun
sudo systemctl start jlau-srun

# 查看状态
sudo systemctl status jlau-srun
```

---

## 📡 路由器插件（OpenWrt）

路由器 7×24 常开，把登录交给它最省事：宿舍里手机、平板、电脑连上 WiFi 就通，不用再挨个点认证页。仓库里有两份实现，按固件版本挑：

| 固件 | 目录 | 运行时 | 包格式 | 说明 |
|------|------|--------|--------|------|
| OpenWrt 22.03 / 23.05（LuCI Master） | [`openwrt-plugin/`](openwrt-plugin/README.md) | Lua 5.1 | `.ipk`（opkg） | 纯 Lua，不依赖 `luasocket` / `openssl` / `curl` |
| OpenWrt 25.12 | [`openwrt-25/`](openwrt-25/README.md) | ucode | `.apk`（apk v3） | LuCI 已转 ucode + JS，整份重写 |

两份都在 Phicomm K2P（MediaTek MT7621）上跑过：单次登录 < 50 ms，Lua 版常驻内存约 1.5 MB。断网自动重连，**重连前先查 AAA 会话表**，会话还在就跳过认证，避免撞「在线设备数超限」和密码错误次数限制。

### 打包 + 安装（22.03 / 23.05，ipk）

```bash
cd openwrt-plugin
./scripts/build-ipk.sh 1.0.0                            # 产物 dist/luci-app-jlau-srun_1.0.0_all.ipk
./scripts/install-to-router.sh root@192.168.1.1 1.0.0   # scp + opkg install
```

### 打包 + 安装（25.12，apk）

```bash
cd openwrt-25
./scripts/build-apk.sh 1.0.0                            # 产物 dist/luci-app-jlau-srun_1.0.0-r1_noarch.apk
./scripts/install-to-router.sh root@192.168.1.1 1.0.0
```

> 25.12 换成了 apk，**没有 `opkg`**；自建包没签名，安装要带 `--allow-untrusted`。

也可以当普通 OpenWrt 包编译：

```bash
cp -r openwrt-plugin <openwrt>/package/jlau-srun     # 25.12 用 openwrt-25
cd <openwrt> && make menuconfig                      # LuCI → Applications → luci-app-jlau-srun
make package/luci-app-jlau-srun/compile V=s
```

### 配置

装完打开 LuCI：**服务 → 校园网自动登录**，填学号 + 密码保存，守护进程自动重启。多网卡路由器（如 WAN + WiFi STA 同时接校园网）会自动发现所有带 IPv4 的上行接口并分别登录，绑定网卡依赖 `curl`（Makefile 已加入依赖）。也可以直接改 `/etc/config/jlau-srun`（权限 600，只有 root 可读）：

```
config jlau-srun 'main'
	option enabled '1'
	option username '2021001234'
	option password '你的密码'
	option portal 'http://202.198.1.80'
	option ac_id '4'
	option interval '30'
```

### 命令行

```bash
jlau-srun login           # 登录一次
jlau-srun status          # 在线状态 + 外网连通（加 --json 给脚本用）
jlau-srun logout          # 下线
jlau-srun devices         # 自助服务 :8800 的在线设备表
jlau-srun probe           # 诊断：门户 / challenge / HTTP 后端
jlau-srun log 50          # 最近日志
/etc/init.d/jlau-srun restart
```

实现取舍（Lua 5.1 没有位运算怎么写 XXTEA、ucode 的 POSIX ERE 坑）与自测流程见两个子目录的 README。

---

## 🐛 常见问题

### 1. 托盘显示「未配置账号，见 config.json」

**原因**: 配置文件中 `user` 或 `password` 为空

**解决方法**: 
1. 点击托盘图标 → 「打开配置文件」
2. 填写你的学号和密码
3. 保存文件后点击「立即登录」或重启应用

### 2. macOS 提示「无法打开，因为无法验证开发者」

**解决方法**:
- 打开「系统设置 → 隐私与安全性」
- 找到被拦截的应用，点击「仍要打开」

### 3. Windows Defender 提示病毒

**原因**: 未签名的应用会被误报

**解决方法**:
- 点击「更多信息 → 仍要运行」
- 或将应用添加到 Windows Defender 白名单

### 4. Linux 提示权限不足

```bash
chmod +x jlau-srun-menubar
```

### 5. 登录失败 / 密码错误

**检查清单**:
- ✅ `config.json` 中账号密码是否正确（注意空格、大小写）
- ✅ 账号是否已在网页端正常登录过
- ✅ 账号是否欠费或被停用
- ✅ 是否连接到校园网 WiFi

**调试方法**:
1. 先用浏览器访问 `http://202.198.1.80` 手动登录测试
2. 查看日志文件（点击「打开日志」）
3. 确认错误提示信息

### 6. 如何查看日志？

**托盘应用**: 点击托盘图标 → 「打开日志」

**Python 脚本**: 
```bash
# 前台运行时直接显示
python3 srun_login.py

# 后台运行时查看日志文件
tail -f srun.log
```

### 7. 如何卸载？

**macOS**:
```bash
# 删除应用
rm -rf /Applications/JLAU校园网.app

# 删除配置和日志
rm -rf ~/.config/jlau-srun
```

**Windows**:
- 直接删除 `.exe` 文件
- 删除 `%APPDATA%\jlau-srun` 目录

**Linux**:
```bash
# 删除应用和配置
rm -rf ~/jlau-srun-menubar ~/.config/jlau-srun
```

**OpenWrt**:
```bash
opkg remove luci-app-jlau-srun      # 25.12 用 apk del luci-app-jlau-srun
rm -f /etc/config/jlau-srun /tmp/jlau-srun.log
```

### 8. OpenWrt 装完 LuCI 里找不到「校园网自动登录」

- 清一次 LuCI 缓存，重启 rpcd / uhttpd：
  ```bash
  rm -rf /tmp/luci-* && /etc/init.d/rpcd restart && /etc/init.d/uhttpd restart
  ```
- 确认 `luci-base` 在位；25.12 还要有 `ucode ucode-mod-fs ucode-mod-math ucode-mod-uci ucode-mod-log`
- 看包到底装上没有：`opkg list-installed | grep jlau`，25.12 用 `apk info -e luci-app-jlau-srun`

### 9. OpenWrt 安装报 `UNTRUSTED signature`

自建包没签名，加 `--allow-untrusted`：

```bash
apk add --allow-untrusted /tmp/luci-app-jlau-srun_1.0.0-r1_noarch.apk
```

### 10. 路由器上反复登录，把手机挤下线？

守护进程默认先查 `rad_user_info`，会话还在就不重复认证，正常不会挤人。设备数配额是学校侧限制（实测同一账号可 3 条会话并发，计数按 `(账号, 内网 IP)` 不按 MAC），检测机制、原理与实测数据见 [设备数限制-检测机制](docs/设备数限制-检测机制.md)。

### 11. macOS 更新时提示旧版本正在运行 / 每次都要去「隐私与安全性」点允许？

- **1.0.8 起**：菜单「检查更新」在 macOS 上会直接询问「下载并自动安装」。确认后程序会自己退出，后台脚本替换 `/Applications/JLAU校园网.app`、清理隔离属性并重新打开，不需要手动退出旧版；自动更新走的不是浏览器下载，也不会再触发 Gatekeeper「仍要打开」。
- 自动更新走系统代理（优先环境变量，macOS 无环境变量时读取系统代理设置），不会因直连 GitHub 下载超时。
- **首次从浏览器下载安装**（以及手动拖 DMG 覆盖安装）仍可能遇到一次 Gatekeeper 提示：未公证的 ad-hoc 签名应用每次新下载都会被隔离。彻底消除需要 Apple Developer ID 签名 + 公证，见下方「签名与公证」。
- 手动覆盖安装前，可先点菜单「退出」再拖入 Applications。

### 12. 怎样让所有用户首次打开也不再弹 Gatekeeper？（签名与公证）

在 GitHub 仓库 **Settings → Secrets and variables → Actions** 配置以下 secrets 后，打 `v*` tag 的 workflow 会自动用 Developer ID 签名（hardened runtime）、公证 `.app` 与 `.dmg` 并装订票据：

| Secret | 说明 |
|---|---|
| `MACOS_CERTIFICATE` | 导出的 **Developer ID Application** 证书 `.p12` 的 base64（`base64 -i cert.p12`） |
| `MACOS_CERTIFICATE_PASSWORD` | `.p12` 导出密码 |
| `MACOS_KEYCHAIN_PASSWORD` | CI 临时钥匙串密码（任意字符串） |
| `MACOS_NOTARY_APPLE_ID` | Apple ID 邮箱（用于 `notarytool`） |
| `MACOS_NOTARY_TEAM_ID` | Apple Developer Team ID |
| `MACOS_NOTARY_PASSWORD` | Apple ID 专用密码（App 专用密码） |

未配置这些 secrets 时保持原来的 ad-hoc 签名；配置后签名/公证失败会直接让构建失败，不会静默产出坏包。

---

## 📚 技术文档

想了解实现细节？查看 [技术文档](docs/TECHNICAL.md)：

- 认证流程与接口分析
- 加密算法实现
- 协议逆向过程
- 源码结构说明

---

## 🤝 贡献

欢迎提交 Issue 和 Pull Request！

### 开发环境

```bash
# Python 客户端
python3 srun_login.py

# Rust 托盘应用
cd menubar
cargo build --release

# OpenWrt 插件自测（本机需要有 lua 5.1 / ucode）
./openwrt-plugin/tests/run_all.sh /usr/bin/lua
./openwrt-25/tests/run_all.sh /usr/bin/ucode
```

---

## 📄 许可

[MIT License](LICENSE)

---

## ⭐ Star History

如果这个项目对你有帮助，欢迎 Star ⭐

---

<p align="center">
  Made with ❤️ for JLAU Students
</p>


