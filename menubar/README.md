# JLAU 校园网 · 菜单栏/托盘客户端（Rust，三端）

常驻菜单栏/托盘的校园网小工具：检测外网连通性，断网自动执行深澜 SRun 认证。
菜单栏显示一个「校」字，点开可看状态、改设置、手动登录/下线。

- macOS 无 Dock 图标（`LSUIElement` / Accessory 策略）
- 协议层纯 Rust 实现，与门户 JS 逐字节一致（有单元测试）
- 设置里直接改「检测间隔」，写入配置文件后立即生效，无需重启
- 菜单「网卡账号」逐张设置独立账号或标为免费区域（免登录），原生输入框，保存即生效

## 三端支持

| 平台 | 托盘 | 打包产物 | 系统弹窗 | 凭据存储 |
|---|---|---|---|---|
| macOS (arm64/x86_64) | NSStatusItem | `.app` + `.dmg` | `osascript` | 钥匙串 |
| Windows (x64) | 通知区域 | `.exe` | PowerShell InputBox | 需写进 config.json |
| Linux (x64) | AppIndicator | `.tar.gz` | `zenity` / `kdialog` | `secret-tool` |

## 编译

```bash
cd menubar
cargo build --release
cargo test            # 加密链路与浏览器对拍
cargo clippy -- -D warnings
```

最低 Rust 1.88（edition 2024 + let-chains）。

### 打包

```bash
# macOS：生成 dist/JLAU校园网.app 与 dist/JLAU校园网-<版本>.dmg
bash deploy/make_dmg.sh

# macOS：只生成 .app
bash deploy/make_app.sh

# Linux：手动打包（或直接用 CI 产物）。文件名带 Cargo.toml 版本。
cargo build --release
version="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -n 1)"
mkdir -p pkg && cp target/release/jlau-srun-menubar pkg/
tar -czf "JLAU校园网-${version}-linux-x64.tar.gz" -C pkg .
```

Windows 用 `cargo build --release` 后取 `target\release\jlau-srun-menubar.exe`。

### dmg 首次打开

未做公证的 app 会被 Gatekeeper 拦一次，任选其一：

```bash
xattr -dr com.apple.quarantine "/Applications/JLAU校园网.app"   # 终端
```
或右键 → 打开 → 再点"打开"。

### 自动更新（macOS）

菜单「检查更新」发现新版本后会询问「下载并自动安装」：后台下载 DMG、挂载并校验，然后旧进程退出，脱离进程组的脚本把新 `.app` 换到原位置、清掉 `com.apple.quarantine` 并重新 `open`。因此：

- 不需要手动退出旧版本；
- 更新走应用内 HTTP 下载（不带浏览器隔离属性），不再反复要求去「隐私与安全性」点允许；
- 从 App Translocation 运行时自动装到 `/Applications/同名.app`；无写入权限时提示失败并保留旧版本；
- 更新请求走系统代理：优先 `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY`，macOS 无环境变量时读取系统代理（`scutil --proxy`），避免直连 GitHub Release 资产超时。

### 签名与公证（可选）

默认 `make_app.sh` 用 ad-hoc 签名。设置 `MACOS_SIGN_IDENTITY` 后改为 Developer ID + hardened runtime 签名；设置 `MACOS_NOTARY_PROFILE`（`xcrun notarytool store-credentials` 创建）后 `make_dmg.sh` 会依次公证并 staple `.app` 与 `.dmg`。GitHub Actions 已支持通过 6 个 secrets 自动启用，清单见根目录 README「签名与公证」。

## CI（GitHub Actions）

`.github/workflows/build.yml`：

- 三个 job 矩阵：`macos-14`（arm64）、`windows-latest`（x64）、`ubuntu-22.04`（x64）
- 每个平台跑 `cargo clippy -D warnings` + `cargo test --release` + `cargo build --release`
- 产物：`.dmg` / `.exe` / `.tar.gz`，上传为 artifact
- 打 `v*` tag 时自动汇总成一个 GitHub Release

Linux job 会先装系统依赖（`libgtk-3-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`libxkbcommon-dev`），
这是 `tray-icon` + `muda` 的 AppIndicator 后端需要的。

发布：

```bash
git tag v1.0.0 && git push origin v1.0.0
```

## 配置

自动查找（先命中先用）：`$JLAU_CONFIG` → `~/Library/Application Support/JLAUSrun/config.json`
→ `~/.config/jlau-srun/config.json` → `%APPDATA%\JLAUSrun\config.json` → 当前目录 / 上一级的 `config.json`。

```json
{
  "portal": "http://202.198.1.80",
  "ac_id": "4",
  "user": "20261794",
  "password": "keychain:jlau-srun",
  "interface_accounts": {
    "en0": { "user": "20261794", "password": "keychain:jlau-srun" },
    "en1": { "mode": "free" }
  },
  "interval": 30,
  "hmd5_mode": "hmac",
  "auto_login": true
}
```

- `password` 写 `keychain:服务名` 时从系统凭据读取（macOS 钥匙串 / Linux secret-tool）
- `interval` 检测间隔秒数，范围 5–3600（菜单里可改）
- `auto_login` 是否断网自动登录
- `interface_accounts`：按网卡单独配置账号，key 为网卡名（如 `en0` / `wlx...`）或 IPv4。条目里 `user` 留空或未命中时回退全局账号；`"mode": "free"` 表示免费区域（免登录）——只探测外网连通性，不发起认证，账号填了也不影响。托盘菜单「网卡账号」自动列出网卡并写入这些条目，不用先知道网卡名；外网本身可通时任何模式都直接判在线、不登录
- `hmd5_mode`：`hmac`（默认）或 `concat`（个别学校变体）
- macOS 自动更新下载的是当前平台 `.dmg` 资产，替换当前 `.app` 并保持 `/Applications` 路径不变
- 网卡选择：macOS 顶部是原生横向分段控件（每段 `网卡名 状态`）；Windows/Linux 用「网卡」子菜单勾选当前网卡。状态区与「立即登录 / 下线」只作用于当前网卡，多网卡时「全部网卡」子菜单提供批量登录/下线
- 多网卡无需额外配置：启动后自动枚举非回环 IPv4 网卡（过滤 utun/bridge/docker 等虚拟接口），每张网卡绑定 `SO_BINDTODEVICE`（Linux）/ `IP_BOUND_IF`（macOS）并绑定源 IP 后分别检测、登录、下线。门户外网探测与门户接口都走各自网卡，互不串线。HTTPS 门户回退默认路由单网卡。

存密码：

```bash
jlau-srun-menubar save-password jlau-srun
```

## 菜单

```
[ en0 在线 | en1 离线 ]        ← macOS 顶部横向网卡选择器（原生 NSSegmentedControl）
──────────────
在线 · 20261794               ← 以下状态/套餐/会话均属于当前选中的网卡
   在线
   套餐 20元包月-学生
   会话 706 分钟 · ↑55.2MB ↓98.3MB
在线设备（2 台） ▸
──────────────
立即登录 / 立即检测 / 下线     ← 登录/下线只作用于当前选中的网卡
全部网卡（1/2 在线） ▸         ← 多于一张网卡时出现：全部立即登录 / 全部下线
──────────────
设置 ▸
    检测间隔（30 秒） ▸  10 秒 / 30 秒 / 60 秒 / 120 秒 / 300 秒 / 自定义…
    断网自动登录 ✓
网卡账号 ▸                      ← 每张网卡：当前账号 / 自动登录 / 免费区域（免登录）/ 设置账号… / 清除独立配置
打开配置文件 / 打开日志
──────────────
退出
```

改「检测间隔」会直接写回 config.json，并让监控线程立刻按新间隔轮询。

## 命令行

独立命令行工具 `jlau-srun`，与托盘共用核心代码，不启动图形界面：

```bash
jlau-srun status     # 当前在线状态、套餐、时长、流量 + 外网连通
jlau-srun devices    # 该账号当前在线的设备（IP / MAC / 上线时间 / 流量 / 时长）
jlau-srun login      # 立即登录
jlau-srun logout     # 下线
jlau-srun help       # 帮助（另有 version）
```

配置查找规则同上，也可用 `JLAU_CONFIG=/path/to/config.json` 指定。结果输出到 stdout，失败信息到 stderr，退出码 0 成功 / 1 失败 / 2 用法错误。`cargo build --release` 后位于 `target/release/jlau-srun`。

`jlau-srun-menubar` 另带调试/工具子命令：

```bash
jlau-srun-menubar check                  # 门户/账号/间隔/外网/会话/流量
jlau-srun-menubar devices                # 在线设备
jlau-srun-menubar login                  # 立刻登录一次（按网卡账号，免费区域跳过）
jlau-srun-menubar check                  # 每张网卡显示生效账号（含免费区域）
jlau-srun-menubar set-interval 45        # 改检测间隔并写盘
jlau-srun-menubar params                 # 打印 token/hmd5/info/chksum，可与 Python 版对拍
jlau-srun-menubar save-password jlau-srun
```

> Windows 的 release 版以 GUI 子系统启动（双击不出现黑框），CLI 输出请用 debug 构建查看。

## 实现要点

- **监控线程**（`monitor.rs`）：`interval` 秒一轮，多目标 204 探测；识别"返回 200 但其实是门户登录页"的劫持。
- **自动登录**：断网 → challenge → 计算 → `srun_portal`；`no_response_data_error` 时回查
  `rad_user_info` 判为在线，避免误报。
- **间隔热更新**：每轮循环重新从 `cfg.interval` 计算等待时间，改完立即生效。
- **跨线程**：菜单事件经 `muda::MenuEvent` → `EventLoopProxy`；状态经 `mpsc` 转发到 winit 事件循环，
  不在工作线程碰 UI。
- **平台抽象**（`platform.rs`）：主目录、打开文件、数值输入框、日志路径、凭据读写各自落地。
- **网卡账号菜单**：`build_accounts_menu` 为每张发现的网卡生成子菜单（当前账号、自动登录 / 免费区域、设置账号…、清除独立配置），原生对话框（macOS `osascript` / Windows `InputBox` / Linux `zenity`·`kdialog`）填账号密码，写入 `config.json` 后发 `CheckNow`；免费区域网卡在监控里只探测连通性不登录。
- **零图片资源**：App 图标由 `tools/make_icon.swift` 用 AppKit 渲染「校」字生成 icns；
  菜单栏直接用系统文字「校」。

## 协议

与上级目录 Python 版相同（详见 `../README.md`）：

```
hmd5   = HMAC-MD5(key=token, msg=password)
info   = "{SRBX1}" + srun_b64(XXTEA(JSON, token))
chksum = SHA1(token+username+token+hmd5+token+ac_id+token+ip+token+200+token+1+token+info)
```

`cargo test` 钉住了两个最容易错的地方：HMAC 语义、info 密文逐字节一致。

## 文件

```
src/main.rs       事件循环 / 菜单栏 / 菜单与设置 / CLI
src/bin/jlau-srun.rs  独立命令行工具（status / devices / login / logout）
src/lib.rs        核心库入口，供上面两个二进制共用
src/monitor.rs    后台线程：检测 + 自动登录 + 命令处理
src/srun.rs       深澜接口（challenge / login / logout / rad_user_info）
src/crypt.rs      XXTEA / 深澜 base64 / HMAC-MD5 / SHA1（含测试）
src/config.rs     配置定位、读写、凭据解析
src/format.rs     人读输出格式（字节换算）
src/platform.rs   平台差异：主目录 / 打开文件 / 输入框 / 日志 / 凭据
tools/            「校」字图标渲染（Swift → icns）
deploy/           make_app.sh / make_dmg.sh / LaunchAgent
```

## 已知限制

- 未做代码公证，macOS 首次打开需去隔离属性（见上）。
- Windows 端不支持写入系统凭据，密码需写在 config.json。
- Linux 托盘依赖 AppIndicator，没有该服务的桌面环境（如纯 i3 无 tray）下不会显示。
- 校园网已在线时重复登录不会踢掉现有会话，但"下线"会。
