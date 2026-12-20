## v1.0.8 (2026-12-20)

### 新增

- **macOS 自动更新**：菜单「检查更新」发现新版本后可直接确认「安装更新」，后台下载 `.dmg`、挂载校验，由脱离进程组的脚本等待旧进程退出后替换 `/Applications` 中的应用、清理 `com.apple.quarantine` 并重新打开
  - 不再需要手动退出旧版本；自动更新不经过浏览器下载，不会再次触发 Gatekeeper「仍要打开」
  - 支持从 App Translocation 自动落到 `/Applications`，无写入权限时保留旧版本并提示
- **CI 可选签名与公证**：配置 `MACOS_CERTIFICATE` 等 6 个 secrets 后，打 `v*` tag 自动用 Developer ID 签名（hardened runtime）、公证并装订 `.app` / `.dmg`，彻底消除所有用户首次打开的 Gatekeeper 提示；未配置时保持 ad-hoc 签名

### 修复

- macOS 手动覆盖安装 DMG 时无需先强行退出旧进程（配合自动更新；手动安装仍建议先退出）
- LaunchAgent 模板增加 `AbandonProcessGroup`，避免更新脚本随旧进程退出被 launchd 清理

---

## v1.0.7 (2026-12-20)

### 新增

- **多网卡支持（全客户端）**：自动发现所有可用 IPv4 网卡（过滤回环、链路本地、隧道与虚拟网桥），逐张网卡绑定设备与源 IP，分别探测外网、登录、下线；本地回环 / HTTPS 门户回退默认路由单网卡
  - **Rust 托盘**：新增「网卡（M/N 在线）」子菜单，显示每张网卡状态并可单独立即登录 / 下线；顶栏操作作用于全部网卡；`jlau-srun` CLI 遍历全部网卡
  - **Python 脚本**：`login / status / logout / daemon` 默认遍历网卡，`--iface` 可只操作指定网卡
  - **OpenWrt 插件**（Lua + ucode）：通过 ubus / ip / ifconfig 发现上行接口，使用 `curl --interface` 绑定接口；`status --json` 新增 `interfaces` 明细，LuCI 显示各网卡状态；打包依赖新增 `curl`

---

## v1.0.6 (2026-12-17)

### 新增

- **命令行工具 `jlau-srun`**：与托盘共用核心代码的独立 CLI，不启动图形界面。支持 `status`（在线状态 / 外网 / 套餐 / 流量）、`devices`（在线设备）、`login`（立即登录）、`logout`（下线）；结果写 stdout，失败信息写 stderr，退出码 0 成功 / 1 失败 / 2 用法错误
- **OpenWrt 插件**：新增 `openwrt-plugin/`（Lua + CBI，适配 OpenWrt 22.03/23.05，产出 `ipk`）与 `openwrt-25/`（ucode + LuCI JS，适配 OpenWrt 25.12，产出 `apk`）
  - LuCI 页「服务 → 校园网自动登录」，填学号密码即用；procd 守护，断网自动重连
  - 重连前先查 AAA 会话表（`rad_user_info`），会话还在就跳过认证，避免挤占「在线设备数」配额和撞密码错误次数限制
  - 无位运算/无 openssl 的裸机上自实现 MD5 / SHA1 / HMAC-MD5 / XXTEA / 换表 base64
  - 自测：加密原语与根目录 `srun_login.py` 逐字节对拍 + 按协议真校验的假门户跑通 login → status → devices → logout

---

## v1.0.5 (2026-11-20)

### 修复

- **Linux 托盘**：官方 Linux 包启动即 panic `GTK has not been initialized. Call gtk::init first.`（`gtk-0.18.2/src/auto/menu.rs:29`）。GTK 后端现在只在 Linux 上显式依赖 `gtk`，并在主线程、建菜单之前调用 `gtk::init()`；winit 的 X11 事件循环里同时泵 GTK 主上下文，托盘项注册和菜单点击才能生效

---

## v1.0.4 (2026-11-19)

### 新增

- **在线设备**：登录自助服务平台「在线信息」，菜单里显示设备台数与每台设备的上线时间、MAC、IP
- **自助服务平台**：一键在浏览器打开 `:8800` 自助服务，带 SSO 参数免验证码登录
- `devices` 命令行子命令：`jlau-srun-menubar devices` 直接打印在线设备

---

## v1.0.3 (2026-11-15)

### 修复

- **下线**：在线会话改走门户同款 Radius DM，不再把 `login_error` 显示成「登录失败」
- **自动登录**：手动下线后暂停自动登录，直到再次点击「立即登录」
- **日志**：失败时写入菜单中的具体原因

---

## v1.0.2 (2026-11-15)

### 新增

- **版本显示**：菜单和托盘提示中显示当前版本号
- **检查更新**：对照 GitHub Release 检查新版本，发现更新后可打开下载页面

---

## v1.0.1 (2026-11-15)

### 修复

- **日志功能**：修复"打开日志"菜单项无效的问题，现在会创建并记录运行状态到 ~/Library/Logs/jlau-srun.log
- **配置重载**：修复启动时未配置账号，后来填写配置仍显示"未配置"的问题；点击"立即检测"或"立即登录"会重新读取配置
- **菜单同步**：后台重读配置后，菜单中的账号、间隔等状态也会相应更新
- **日志时间**：改为可读的 YYYY-MM-DD HH:MM:SS 格式

### 改进

- **错误提示**：打开配置文件或日志文件失败时，会在菜单中显示具体错误
- **CI 优化**：平时推送只做 lint 和 test，打 tag 时才触发完整构建，显著降低构建频率

---

## v1.0.0 (2026-11-15)

首次发布。
