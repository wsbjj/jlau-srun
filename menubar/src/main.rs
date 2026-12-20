// Windows release 下以 GUI 子系统启动，避免双击出现控制台黑框。
// 需要 CLI 输出时请用 debug 构建，或把输出重定向到日志。
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

//! JLAU 校园网菜单栏常驻工具
//!
//! 常驻 macOS 菜单栏（文字「校」），监控外网连通性，断网自动执行深澜 SRun 认证。

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Instant;

use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use jlau_srun_menubar::config::{self, Config, InterfaceAccount};
use jlau_srun_menubar::format::human_bytes;
use jlau_srun_menubar::monitor::{self, Command, InterfaceState, Status, Update};
use jlau_srun_menubar::net;
use jlau_srun_menubar::selfservice::{self, Device};
use jlau_srun_menubar::srun::{OnlineInfo, SrunClient};
use jlau_srun_menubar::{crypt, platform, update};

const BADGE: &str = "校";

const ID_LOGIN: &str = "login";
const ID_CHECK: &str = "check";
const ID_LOGOUT: &str = "logout";
const ID_CONFIG: &str = "config";
const ID_LOG: &str = "log";
const ID_UPDATE: &str = "update";
const ID_QUIT: &str = "quit";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const ID_TOGGLE_AUTO: &str = "toggle_auto";
const ID_DEVICES_REFRESH: &str = "devices_refresh";
const ID_SELF_SERVICE: &str = "self_service";
const ID_INTERVAL_CUSTOM: &str = "interval_custom";
const INTERVAL_PREFIX: &str = "interval_";
const IFACE_SELECT_PREFIX: &str = "iface_select:";
const IFACE_MODE_AUTO_PREFIX: &str = "iface_mode_auto:";
const IFACE_MODE_FREE_PREFIX: &str = "iface_mode_free:";
const IFACE_SET_ACCT_PREFIX: &str = "iface_set_acct:";
const IFACE_CLEAR_ACCT_PREFIX: &str = "iface_clear_acct:";
const ID_LOGIN_ALL: &str = "login_all";
const ID_LOGOUT_ALL: &str = "logout_all";
const PRESETS: [u64; 5] = [10, 30, 60, 120, 300];
/// 在线设备列表的自动刷新间隔
const DEVICES_TTL: std::time::Duration = std::time::Duration::from_secs(300);

// ---------------------------------------------------------------------------
// 事件
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
enum UserEvent {
    // Update 含配置和在线信息，直接放进枚举会把每个事件都撑到数百字节。
    Update(Box<Update>),
    Menu(String),
    UpdateChecked(Box<update::UpdateReport>),
    #[cfg(target_os = "macos")]
    UpdateInstalled(Result<String, String>),
    Devices(Result<Vec<Device>, String>),
}

// ---------------------------------------------------------------------------
// 应用状态
// ---------------------------------------------------------------------------
struct App {
    tray: Option<TrayIcon>,
    cfg: Config,
    cfg_path: Option<PathBuf>,
    status: Status,
    detail: String,
    info: Option<OnlineInfo>,
    /// 每张网卡的状态（多网卡分别登录）
    interfaces: Vec<InterfaceState>,
    /// 顶部横向选择条选中的网卡 key（ip；无 IP 时为网卡名）
    selected_iface: Option<String>,
    last_check: Option<Instant>,
    cmd_tx: Sender<Command>,
    proxy: EventLoopProxy<UserEvent>,
    /// 已发现、比当前安装更新的版本号。
    newer_version: Option<String>,
    checking_update: bool,
    /// 正在下载 / 准备自动更新
    updating: bool,
    /// 自助服务「在线信息」里的设备列表
    devices: Option<Vec<Device>>,
    devices_error: Option<String>,
    /// 上次发起设备查询的时间，用来限流
    devices_attempt: Option<Instant>,
    fetching_devices: bool,
    /// 上次渲染的指纹，避免菜单无谓重建
    rendered: String,
}

impl App {
    fn new(cfg: Config, cfg_path: Option<PathBuf>, cmd_tx: Sender<Command>, proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            tray: None,
            cfg,
            cfg_path,
            status: Status::Checking,
            detail: "启动中…".into(),
            info: None,
            interfaces: Vec::new(),
            selected_iface: None,
            last_check: None,
            cmd_tx,
            proxy,
            newer_version: None,
            checking_update: false,
            updating: false,
            devices: None,
            devices_error: None,
            devices_attempt: None,
            fetching_devices: false,
            rendered: String::new(),
        }
    }

    fn status_label(status: &Status) -> &'static str {
        match status {
            Status::Online => "在线",
            Status::LoggedIn => "已登录",
            Status::Offline => "离线",
            Status::Checking => "检测中",
            Status::LoggingIn => "登录中",
            Status::Error => "异常",
            Status::Unconfigured => "未配置",
        }
    }

    /// 当前选中的网卡；未选择时优先选在线的，再退回第一张。
    fn selected_state(&self) -> Option<&InterfaceState> {
        self.selected_iface
            .as_deref()
            .and_then(|key| self.interfaces.iter().find(|st| st.key() == key))
            .or_else(|| {
                self.interfaces
                    .iter()
                    .find(|st| matches!(st.status, Status::Online | Status::LoggedIn))
            })
            .or_else(|| self.interfaces.first())
    }

    #[cfg(target_os = "macos")]
    fn selected_index(&self) -> usize {
        let Some(st) = self.selected_state() else {
            return 0;
        };
        let key = st.key();
        self.interfaces
            .iter()
            .position(|item| item.key() == key)
            .unwrap_or(0)
    }

    fn status_line(&self) -> String {
        let status = self
            .selected_state()
            .map(|st| &st.status)
            .unwrap_or(&self.status);
        let label = Self::status_label(status);
        let who = match self.selected_state() {
            Some(st) => self
                .cfg
                .account_user_label(Some(st.name.as_str()), Some(st.ip.as_str())),
            None => self.cfg.account_user_label(None, None),
        };
        if who == "未配置" {
            label.to_string()
        } else {
            format!("{label} · {who}")
        }
    }

    fn tooltip(&self) -> String {
        let detail = self
            .selected_state()
            .map(|st| st.detail.as_str())
            .unwrap_or(self.detail.as_str());
        format!("JLAU 校园网 {APP_VERSION} · {}\n{detail}", self.status_line())
    }

    /// 「在线设备」子菜单：标题带台数，每行是 IP · 上线时间 · MAC。
    fn build_devices_menu(&self) -> Submenu {
        let title = match (&self.devices, &self.devices_error) {
            (Some(list), _) => format!("在线设备（{} 台）", list.len()),
            (None, Some(_)) => "在线设备（获取失败）".to_string(),
            (None, None) => "在线设备（获取中…）".to_string(),
        };
        let submenu = Submenu::with_id("devices", title, true);
        match &self.devices {
            Some(list) if list.is_empty() => {
                let _ = submenu.append(&MenuItem::new("当前没有在线设备", false, None));
            }
            Some(list) => {
                for device in list {
                    let _ = submenu.append(&MenuItem::new(device.summary(), false, None));
                }
            }
            None => {
                if let Some(err) = &self.devices_error {
                    let _ = submenu.append(&MenuItem::new(format!("  {err}"), false, None));
                }
            }
        }
        let _ = submenu.append(&PredefinedMenuItem::separator());
        let label = if self.fetching_devices { "正在刷新…" } else { "刷新设备" };
        let refresh = MenuItem::with_id(ID_DEVICES_REFRESH, label, !self.fetching_devices, None);
        let _ = submenu.append(&refresh);
        submenu
    }

    /// 非 macOS：用「网卡」子菜单提供选中切换（macOS 用顶部横向分段控件）
    #[cfg(not(target_os = "macos"))]
    fn build_interfaces_menu(&self) -> Submenu {
        let online = self
            .interfaces
            .iter()
            .filter(|s| matches!(s.status, Status::Online | Status::LoggedIn))
            .count();
        let title = if self.interfaces.is_empty() {
            "网卡（0）".to_string()
        } else {
            format!("网卡（{online}/{} 在线）", self.interfaces.len())
        };
        let submenu = Submenu::with_id("interfaces", title, true);
        if self.interfaces.is_empty() {
            let _ = submenu.append(&MenuItem::new("未发现可用网卡", false, None));
            return submenu;
        }
        let selected = self.selected_state().map(InterfaceState::key);
        for st in &self.interfaces {
            let checked = selected.as_deref() == Some(st.key().as_str());
            let item = CheckMenuItem::with_id(
                format!("{IFACE_SELECT_PREFIX}{}", st.key()),
                st.summary(),
                true,
                checked,
                None,
            );
            let _ = submenu.append(&item);
        }
        submenu
    }

    /// 每张网卡的原生菜单设置：账号、免费区域（免登录）
    fn build_accounts_menu(&self) -> Submenu {
        let submenu = Submenu::with_id("iface_accounts", "网卡账号", true);
        if self.interfaces.is_empty() {
            let _ = submenu.append(&MenuItem::new("未发现可用网卡", false, None));
            return submenu;
        }
        for st in &self.interfaces {
            // 优先用已保存的条目 key（网卡名或 IP），没有则默认用网卡名
            let key = if self.cfg.interface_accounts.contains_key(&st.name) {
                st.name.as_str()
            } else if !st.ip.is_empty() && self.cfg.interface_accounts.contains_key(&st.ip) {
                st.ip.as_str()
            } else {
                st.name.as_str()
            };
            let entry = self.cfg.interface_accounts.get(key);
            let free = entry.is_some_and(InterfaceAccount::is_free);
            let has_entry = entry.is_some();
            let current = if free {
                "免费区域（免登录）".to_string()
            } else if let Some(user) = entry
                .map(|e| e.user.trim())
                .filter(|u| !u.is_empty())
            {
                format!("{user}（独立账号）")
            } else if self.cfg.user.trim().is_empty() {
                "未配置（默认账号）".to_string()
            } else {
                format!("{}（默认账号）", self.cfg.user.trim())
            };

            let where_ = if st.ip.is_empty() {
                st.name.clone()
            } else {
                format!("{} · {}", st.name, st.ip)
            };
            let item = Submenu::with_id(format!("iface_acct:{key}"), where_, true);
            let _ = item.append(&MenuItem::new(format!("当前账号: {current}"), false, None));
            let _ = item.append(&PredefinedMenuItem::separator());
            let auto = CheckMenuItem::with_id(
                format!("{IFACE_MODE_AUTO_PREFIX}{key}"),
                "自动登录",
                true,
                !free,
                None,
            );
            let free_item = CheckMenuItem::with_id(
                format!("{IFACE_MODE_FREE_PREFIX}{key}"),
                "免费区域（免登录）",
                true,
                free,
                None,
            );
            let _ = item.append_items(&[&auto, &free_item]);
            let _ = item.append(&PredefinedMenuItem::separator());
            let set = MenuItem::with_id(
                format!("{IFACE_SET_ACCT_PREFIX}{key}"),
                "设置账号…",
                true,
                None,
            );
            let clear = MenuItem::with_id(
                format!("{IFACE_CLEAR_ACCT_PREFIX}{key}"),
                "清除独立配置（用默认账号）",
                has_entry,
                None,
            );
            let _ = item.append_items(&[&set, &clear]);
            let _ = submenu.append(&item);
        }
        submenu
    }

    fn build_menu(&self) -> Menu {
        let menu = Menu::new();

        // macOS：第 0 项占位，随后由 install_interface_selector 换成横向分段控件
        #[cfg(target_os = "macos")]
        if !self.interfaces.is_empty() {
            let _ = menu.append(&MenuItem::new("网卡选择", true, None));
            let _ = menu.append(&PredefinedMenuItem::separator());
        }

        let _ = menu.append(&MenuItem::new(self.status_line(), false, None));
        let detail = self
            .selected_state()
            .map(|st| st.detail.clone())
            .unwrap_or_else(|| self.detail.clone());
        let _ = menu.append(&MenuItem::new(format!("   {detail}"), false, None));

        let info = self
            .selected_state()
            .and_then(|st| st.info.as_ref())
            .or(self.info.as_ref());
        if let Some(info) = info
            && info.online
        {
            {
                if !info.product.is_empty() {
                    let _ = menu.append(&MenuItem::new(
                        format!("   套餐 {}", info.product),
                        false,
                        None,
                    ));
                }
                if info.sum_seconds > 0 {
                    let _ = menu.append(&MenuItem::new(
                        format!(
                            "   会话 {} 分钟 · ↑{} ↓{}",
                            info.sum_seconds / 60,
                            human_bytes(info.bytes_out),
                            human_bytes(info.bytes_in)
                        ),
                        false,
                        None,
                    ));
                }
            }
        }

        let _ = menu.append(&self.build_devices_menu());
        let _ = menu.append(&self.build_accounts_menu());
        #[cfg(not(target_os = "macos"))]
        let _ = menu.append(&self.build_interfaces_menu());

        let _ = menu.append(&PredefinedMenuItem::separator());

        let login = MenuItem::with_id(ID_LOGIN, "立即登录", true, None);
        let check = MenuItem::with_id(ID_CHECK, "立即检测", true, None);
        let logout = MenuItem::with_id(ID_LOGOUT, "下线", true, None);
        let _ = menu.append_items(&[&login, &check, &logout]);

        if self.interfaces.len() > 1 {
            let online = self
                .interfaces
                .iter()
                .filter(|s| matches!(s.status, Status::Online | Status::LoggedIn))
                .count();
            let batch = Submenu::with_id(
                "all_interfaces",
                format!("全部网卡（{online}/{} 在线）", self.interfaces.len()),
                true,
            );
            let login_all = MenuItem::with_id(ID_LOGIN_ALL, "全部立即登录", true, None);
            let logout_all = MenuItem::with_id(ID_LOGOUT_ALL, "全部下线", true, None);
            let _ = batch.append_items(&[&login_all, &logout_all]);
            let _ = menu.append(&batch);
        }

        let _ = menu.append(&PredefinedMenuItem::separator());

        // ---- 设置 ----
        let settings = Submenu::with_id("settings", "设置", true);

        let intervals = Submenu::with_id(
            "settings_interval",
            format!("检测间隔（{} 秒）", self.cfg.interval),
            true,
        );
        for secs in PRESETS {
            let item = CheckMenuItem::with_id(
                format!("{INTERVAL_PREFIX}{secs}"),
                format!("{secs} 秒"),
                true,
                self.cfg.interval == secs,
                None,
            );
            let _ = intervals.append(&item);
        }
        let _ = intervals.append(&PredefinedMenuItem::separator());
        let custom = MenuItem::with_id(ID_INTERVAL_CUSTOM, "自定义…", true, None);
        let _ = intervals.append(&custom);

        let auto = CheckMenuItem::with_id(
            ID_TOGGLE_AUTO,
            "断网自动登录",
            true,
            self.cfg.auto_login,
            None,
        );

        let _ = settings.append(&intervals);
        let _ = settings.append(&auto);
        let _ = menu.append(&settings);

        // ---- 其他 ----
        let cfg_item = MenuItem::with_id(ID_CONFIG, "打开配置文件", true, None);
        let log_item = MenuItem::with_id(ID_LOG, "打开日志", true, None);
        let self_service = MenuItem::with_id(ID_SELF_SERVICE, "自助服务平台", true, None);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&self_service);
        let _ = menu.append_items(&[&cfg_item, &log_item]);

        let _ = menu.append(&PredefinedMenuItem::separator());
        let version_label = match &self.newer_version {
            Some(version) => format!("版本 {APP_VERSION} · 可更新到 {version}"),
            None => format!("版本 {APP_VERSION}"),
        };
        let version = MenuItem::new(version_label, false, None);
        let update_label = if self.updating {
            "正在准备更新…"
        } else if self.checking_update {
            "正在检查更新…"
        } else {
            "检查更新"
        };
        let update = MenuItem::with_id(
            ID_UPDATE,
            update_label,
            !self.checking_update && !self.updating,
            None,
        );
        let _ = menu.append_items(&[&version, &update]);

        let _ = menu.append(&PredefinedMenuItem::separator());
        let quit = MenuItem::with_id(ID_QUIT, "退出", true, None);
        let _ = menu.append(&quit);

        menu
    }

    fn refresh(&mut self, force: bool) {
        let devices_key = match &self.devices {
            Some(list) => list
                .iter()
                .map(Device::summary)
                .collect::<Vec<_>>()
                .join(","),
            None => format!("err:{}", self.devices_error.as_deref().unwrap_or("")),
        };
        let ifaces_key = self
            .interfaces
            .iter()
            .map(|s| format!("{}|{}|{:?}|{}", s.name, s.ip, s.status, s.detail))
            .collect::<Vec<_>>()
            .join(",");
        let selected_key = self.selected_state().map(|st| st.key()).unwrap_or_default();
        let iface_accts_key = serde_json::to_string(&self.cfg.interface_accounts).unwrap_or_default();
        let fingerprint = format!(
            "{:?}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.status,
            self.detail,
            self.cfg.user,
            iface_accts_key,
            self.cfg.interval,
            self.cfg.auto_login,
            self.newer_version.as_deref().unwrap_or(""),
            self.checking_update,
            self.updating,
            self.fetching_devices,
            devices_key,
            ifaces_key,
            selected_key,
            self.info
                .as_ref()
                .map(|i| format!("{}|{}|{}", i.online, i.sum_seconds, i.product))
                .unwrap_or_default()
        );
        if !force && fingerprint == self.rendered {
            return;
        }
        self.rendered = fingerprint;

        let menu = self.build_menu();
        #[cfg(target_os = "macos")]
        if !self.interfaces.is_empty() {
            let labels: Vec<String> = self
                .interfaces
                .iter()
                .map(|st| format!("{} {}", st.name, st.short_status()))
                .collect();
            let selected = self.selected_index();
            let keys: Vec<String> = self.interfaces.iter().map(InterfaceState::key).collect();
            let proxy = self.proxy.clone();
            platform::install_interface_selector(&menu, &labels, selected, move |idx| {
                if let Some(key) = keys.get(idx) {
                    let _ = proxy.send_event(UserEvent::Menu(format!("{IFACE_SELECT_PREFIX}{key}")));
                }
            });
        }
        let Some(tray) = &self.tray else { return };
        let _ = tray.set_icon(None);
        tray.set_title(Some(BADGE));
        let _ = tray.set_tooltip(Some(self.tooltip()));
        tray.set_menu(Some(Box::new(menu)));
    }

    /// 查一次自助服务「在线信息」。`force=false` 时按 TTL 限流。
    fn refresh_devices(&mut self, force: bool) {
        if self.fetching_devices {
            return;
        }
        if !force
            && let Some(at) = self.devices_attempt
            && at.elapsed() < DEVICES_TTL
        {
            return;
        }
        if self.cfg.user.is_empty() {
            self.devices = None;
            self.devices_error = Some("未配置账号".into());
            self.devices_attempt = Some(Instant::now());
            self.refresh(true);
            return;
        }
        let Some(password) = self.cfg.resolve_password() else {
            self.devices = None;
            self.devices_error = Some("未配置密码".into());
            self.devices_attempt = Some(Instant::now());
            self.refresh(true);
            return;
        };

        let base = self.cfg.self_service_base();
        let user = self.cfg.user.clone();
        let proxy = self.proxy.clone();
        self.fetching_devices = true;
        self.devices_attempt = Some(Instant::now());
        self.refresh(true);

        let spawned = std::thread::Builder::new()
            .name("jlau-devices".into())
            .spawn(move || {
                let result = selfservice::fetch_devices(&base, &user, &password);
                let _ = proxy.send_event(UserEvent::Devices(result));
            });
        if spawned.is_err() {
            self.fetching_devices = false;
            self.devices_error = Some("无法启动设备查询线程".into());
            self.refresh(true);
        }
    }

    fn persist(&mut self) -> Result<(), String> {
        let path = self
            .cfg_path
            .clone()
            .unwrap_or_else(Config::default_path);
        self.cfg.save(&path)?;
        self.cfg_path = Some(path);
        Ok(())
    }

    fn set_interval(&mut self, secs: u64) {
        let secs = secs.clamp(5, 3600);
        self.cfg.interval = secs;
        match self.persist() {
            Ok(()) => self.detail = format!("检测间隔已设为 {secs} 秒"),
            Err(e) => self.detail = format!("保存失败: {e}"),
        }
        // 让监控线程立刻重读配置
        let _ = self.cmd_tx.send(Command::CheckNow);
        self.refresh(true);
    }

    fn toggle_auto_login(&mut self) {
        self.cfg.auto_login = !self.cfg.auto_login;
        match self.persist() {
            Ok(()) => {
                self.detail = if self.cfg.auto_login {
                    "已开启断网自动登录".into()
                } else {
                    "已关闭断网自动登录".into()
                }
            }
            Err(e) => self.detail = format!("保存失败: {e}"),
        }
        let _ = self.cmd_tx.send(Command::CheckNow);
        self.refresh(true);
    }

    fn set_interface_mode(&mut self, key: &str, free: bool) {
        let empty = {
            let entry = self
                .cfg
                .interface_accounts
                .entry(key.to_string())
                .or_default();
            if free {
                entry.mode = "free".into();
                false
            } else {
                entry.mode.clear();
                entry.user.trim().is_empty() && entry.password.is_empty()
            }
        };
        if empty {
            self.cfg.interface_accounts.remove(key);
        }
        let message = if free {
            format!("{key} 已设为免费区域（免登录）")
        } else {
            format!("{key} 已切换为自动登录")
        };
        match self.persist() {
            Ok(()) => {
                self.detail = message.clone();
                let _ = platform::log_status(&message);
            }
            Err(e) => self.detail = format!("保存失败: {e}"),
        }
        let _ = self.cmd_tx.send(Command::CheckNow);
        self.refresh(true);
    }

    fn prompt_interface_account(&mut self, key: &str) {
        let existing = self.cfg.interface_accounts.get(key).cloned();
        let current_user = existing
            .as_ref()
            .map(|e| e.user.trim())
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.cfg.user.clone());
        let title = format!("JLAU 校园网 · {key}");
        let Some(user_raw) = platform::prompt_text(
            &title,
            &format!("{key} 的校园网账号（学号）："),
            &current_user,
        ) else {
            return;
        };
        let user = user_raw.trim().to_string();
        if user.is_empty() {
            self.detail = "账号不能为空，未保存".into();
            self.refresh(true);
            return;
        }
        let keep_hint = existing
            .as_ref()
            .is_some_and(|e| !e.password.is_empty());
        let prompt = if keep_hint {
            format!("{key} 的校园网密码（留空保留原密码）：")
        } else {
            format!("{key} 的校园网密码：")
        };
        let Some(pwd_raw) = platform::prompt_password(&title, &prompt) else {
            return;
        };
        let password = if pwd_raw.is_empty() {
            existing.as_ref().map(|e| e.password.clone()).unwrap_or_default()
        } else {
            pwd_raw
        };
        if password.is_empty() {
            self.detail = "密码不能为空，未保存".into();
            self.refresh(true);
            return;
        }
        self.cfg.interface_accounts.insert(
            key.to_string(),
            InterfaceAccount {
                user: user.clone(),
                password,
                mode: String::new(),
            },
        );
        let message = format!("{key} 已设为账号 {user}（自动登录）");
        match self.persist() {
            Ok(()) => {
                self.detail = message.clone();
                let _ = platform::log_status(&message);
            }
            Err(e) => self.detail = format!("保存失败: {e}"),
        }
        let _ = self.cmd_tx.send(Command::CheckNow);
        self.refresh(true);
    }

    fn clear_interface_account(&mut self, key: &str) {
        self.cfg.interface_accounts.remove(key);
        let message = format!("{key} 已清除独立配置，使用默认账号");
        match self.persist() {
            Ok(()) => {
                self.detail = message.clone();
                let _ = platform::log_status(&message);
            }
            Err(e) => self.detail = format!("保存失败: {e}"),
        }
        let _ = self.cmd_tx.send(Command::CheckNow);
        self.refresh(true);
    }

    fn handle_menu(&mut self, id: &str) {
        if let Some(key) = id.strip_prefix(IFACE_MODE_FREE_PREFIX) {
            self.set_interface_mode(key, true);
            return;
        }
        if let Some(key) = id.strip_prefix(IFACE_MODE_AUTO_PREFIX) {
            self.set_interface_mode(key, false);
            return;
        }
        if let Some(key) = id.strip_prefix(IFACE_SET_ACCT_PREFIX) {
            self.prompt_interface_account(key);
            return;
        }
        if let Some(key) = id.strip_prefix(IFACE_CLEAR_ACCT_PREFIX) {
            self.clear_interface_account(key);
            return;
        }
        if let Some(key) = id.strip_prefix(IFACE_SELECT_PREFIX) {
            if self.interfaces.iter().any(|st| st.key() == key) {
                self.selected_iface = Some(key.to_string());
                self.refresh(true);
            }
            return;
        }
        if let Some(rest) = id.strip_prefix(INTERVAL_PREFIX) {
            if rest == "custom" {
                if let Some(secs) = platform::prompt_number("JLAU 校园网", "检测间隔（秒，5–3600）：", self.cfg.interval) {
                    self.set_interval(secs);
                }
            } else if let Ok(secs) = rest.parse::<u64>() {
                self.set_interval(secs);
            }
            return;
        }

        match id {
            ID_LOGIN => {
                let cmd = match self.selected_state() {
                    Some(st) => Command::LoginIface(st.key()),
                    None => Command::LoginNow,
                };
                let _ = self.cmd_tx.send(cmd);
            }
            ID_CHECK => {
                let _ = self.cmd_tx.send(Command::CheckNow);
            }
            ID_LOGOUT => {
                let cmd = match self.selected_state() {
                    Some(st) => Command::LogoutIface(st.key()),
                    None => Command::Logout,
                };
                let _ = self.cmd_tx.send(cmd);
            }
            ID_LOGIN_ALL => {
                let _ = self.cmd_tx.send(Command::LoginNow);
            }
            ID_LOGOUT_ALL => {
                let _ = self.cmd_tx.send(Command::Logout);
            }
            ID_TOGGLE_AUTO => self.toggle_auto_login(),
            ID_CONFIG => {
                let path = self.cfg_path.clone().unwrap_or_else(Config::default_path);
                if !path.exists() {
                    if let Err(e) = self.cfg.save(&path) {
                        self.detail = format!("创建配置失败: {e}");
                        self.refresh(true);
                        return;
                    }
                    self.cfg_path = Some(path.clone());
                }
                if let Err(e) = platform::open_text_file(&path) {
                    self.detail = format!("打开配置失败: {e}");
                    self.refresh(true);
                }
            }
            ID_LOG => {
                if let Err(e) = platform::log_status("打开日志") {
                    self.detail = format!("日志文件不可用: {e}");
                    self.refresh(true);
                    return;
                }
                if let Err(e) = platform::open_text_file(&platform::log_path()) {
                    self.detail = format!("打开日志失败: {e}");
                    self.refresh(true);
                }
            }
            ID_DEVICES_REFRESH => self.refresh_devices(true),
            ID_SELF_SERVICE => {
                let base = self.cfg.self_service_base();
                // 带 SSO 参数打开浏览器，省掉一次验证码登录；没密码就退回首页
                let url = match self.cfg.resolve_password() {
                    Some(password) if !self.cfg.user.is_empty() => {
                        selfservice::sso_url(&base, &self.cfg.user, &password)
                    }
                    _ => selfservice::home_url(&base),
                };
                match platform::open_url(&url) {
                    Ok(()) => self.detail = "已在浏览器打开自助服务平台".into(),
                    Err(e) => self.detail = format!("打开自助服务平台失败: {e}"),
                }
                self.refresh(true);
            }
            ID_UPDATE => self.check_for_update(),
            ID_QUIT => {
                let _ = self.cmd_tx.send(Command::Quit);
                std::process::exit(0);
            }
            _ => {}
        }
    }

    fn check_for_update(&mut self) {
        if self.checking_update || self.updating {
            return;
        }
        self.checking_update = true;
        self.detail = "正在检查更新…".into();
        self.refresh(true);
        let proxy = self.proxy.clone();
        if std::thread::Builder::new()
            .name("jlau-update".into())
            .spawn(move || {
                let report = update::check(APP_VERSION);
                let _ = proxy.send_event(UserEvent::UpdateChecked(Box::new(report)));
            })
            .is_err()
        {
            self.checking_update = false;
            self.detail = "无法启动更新检查".into();
            self.refresh(true);
        }
    }

    fn show_update(&mut self, report: update::UpdateReport) {
        self.checking_update = false;
        self.newer_version = if report.newer { report.latest.clone() } else { None };
        self.detail = report.summary.clone();
        let _ = platform::log_status(&report.summary);
        self.refresh(true);
        if report.newer {
            #[cfg(target_os = "macos")]
            if let Some(url) = report.download_url.clone() {
                let message = format!(
                    "{}\n是否下载并自动安装？程序会自动退出，安装完成后重新打开。",
                    report.summary
                );
                if platform::confirm("JLAU 校园网", &message) {
                    let version = report.latest.clone().unwrap_or_default();
                    self.start_update(url, version);
                }
                return;
            }
            let message = format!("{}\n是否打开下载页面？", report.summary);
            if platform::confirm("JLAU 校园网", &message)
                && let Some(page) = report.page
                && let Err(err) = platform::open_url(&page)
            {
                self.detail = format!("打开下载页面失败: {err}");
                self.refresh(true);
            }
        } else {
            platform::alert("JLAU 校园网", &report.summary);
        }
    }

    #[cfg(target_os = "macos")]
    fn start_update(&mut self, url: String, version: String) {
        if self.updating {
            return;
        }
        self.updating = true;
        self.detail = format!("正在下载更新 v{version}…");
        let _ = platform::log_status(&self.detail);
        self.refresh(true);
        let proxy = self.proxy.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("jlau-update-install".into())
            .spawn(move || {
                let result = update::install_macos_update(&url, &version);
                let _ = proxy.send_event(UserEvent::UpdateInstalled(result));
            })
        {
            self.updating = false;
            self.detail = format!("无法启动更新线程: {e}");
            self.refresh(true);
        }
    }

    #[cfg(target_os = "macos")]
    fn handle_update_installed(&mut self, result: Result<String, String>) {
        self.updating = false;
        match result {
            Ok(message) => {
                self.detail = message.clone();
                let _ = platform::log_status(&message);
                self.refresh(true);
                let _ = self.cmd_tx.send(Command::Quit);
                std::process::exit(0);
            }
            Err(e) => {
                let detail = format!("自动更新失败: {e}");
                self.detail = detail.clone();
                let _ = platform::log_status(&detail);
                self.refresh(true);
                platform::alert(
                    "JLAU 校园网",
                    &format!("{detail}\n可点「检查更新」前往下载页面手动安装。"),
                );
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            let menu = self.build_menu();
            match TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip(self.tooltip())
                .with_title(BADGE)
                .with_menu_on_left_click(true)
                .build()
            {
                Ok(tray) => {
                    self.tray = Some(tray);
                    self.refresh(true);
                    let _ = self.cmd_tx.send(Command::CheckNow);
                    self.refresh_devices(true);
                }
                Err(e) => eprintln!("创建菜单栏图标失败: {e}"),
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Update(u) => {
                let label = match u.status {
                    Status::Online => "在线".to_string(),
                    Status::LoggedIn => "登录成功".to_string(),
                    Status::Offline => "离线".to_string(),
                    Status::Checking => "检测中".to_string(),
                    Status::LoggingIn => "登录中".to_string(),
                    Status::Error => u.detail.clone(),
                    Status::Unconfigured => "未配置账号或密码".to_string(),
                };
                let _ = platform::log_status(&label);
                if let Some(cfg) = u.config {
                    self.cfg = cfg;
                }
                if let Some(path) = u.config_path {
                    self.cfg_path = Some(path);
                }
                self.status = u.status;
                self.detail = u.detail;
                self.info = u.info;
                self.interfaces = u.interfaces;
                if let Some(selected) = &self.selected_iface
                    && !self.interfaces.iter().any(|st| st.key() == *selected)
                {
                    self.selected_iface = None;
                }
                self.last_check = u.checked_at;
                self.refresh(false);
                if matches!(self.status, Status::Online | Status::LoggedIn) {
                    self.refresh_devices(false);
                }
            }
            UserEvent::Devices(result) => {
                self.fetching_devices = false;
                match result {
                    Ok(list) => {
                        let _ = platform::log_status(&format!("在线设备 {} 台", list.len()));
                        self.devices = Some(list);
                        self.devices_error = None;
                    }
                    Err(e) => {
                        let _ = platform::log_status(&format!("设备查询失败: {e}"));
                        self.devices = None;
                        self.devices_error = Some(e);
                    }
                }
                self.refresh(true);
            }
            UserEvent::Menu(id) => self.handle_menu(&id),
            UserEvent::UpdateChecked(report) => self.show_update(*report),
            #[cfg(target_os = "macos")]
            UserEvent::UpdateInstalled(result) => self.handle_update_installed(result),
        }
    }

    /// winit 每轮事件循环都会经过这里。Linux 上没有独立的 GTK 主循环，
    /// 托盘项注册和菜单点击都靠这里把 GTK/GDBus 事件派发出去，
    /// 顺便把等待超时压到几十毫秒，避免空闲时长时间没人泵。
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        platform::pump_gui();
        #[cfg(target_os = "linux")]
        {
            const GTK_PUMP: std::time::Duration = std::time::Duration::from_millis(50);
            _event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
                Instant::now() + GTK_PUMP,
            ));
        }
    }

    fn window_event(&mut self, _e: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
}

// ---------------------------------------------------------------------------
// 无界面工具模式
// ---------------------------------------------------------------------------
fn cli_targets(cfg: &Config) -> Vec<Option<net::Interface>> {
    if net::portal_is_loopback(&cfg.portal) || !net::portal_can_bind(&cfg.portal) {
        return vec![None];
    }
    let list = net::list_interfaces();
    if list.is_empty() {
        return vec![None];
    }
    let preferred = net::default_local_ip(&cfg.portal);
    net::order_interfaces(list, preferred)
        .into_iter()
        .map(Some)
        .collect()
}

fn cli_mode(args: &[String]) -> bool {
    if args.iter().any(|arg| arg == "version") {
        println!("{APP_VERSION}");
        return true;
    }
    if args.iter().any(|arg| arg == "check-update") {
        let report = update::check(APP_VERSION);
        println!("{}", report.summary);
        if let Some(page) = report.page {
            println!("{page}");
        }
        return true;
    }

    let (cfg, path) = Config::load_or_default();
    let client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);

    if args.iter().any(|a| a == "check") {
        println!(
            "配置: {}",
            path.map(|p| p.display().to_string())
                .unwrap_or_else(|| "未找到".into())
        );
        println!("门户: {} ac_id={}", cfg.portal, cfg.ac_id);
        println!(
            "账号: {}",
            if cfg.user.is_empty() { "(未配置)" } else { &cfg.user }
        );
        println!("间隔: {} 秒 · 自动登录 {}", cfg.interval, cfg.auto_login);
        let targets = cli_targets(&cfg);
        println!("网卡: {} 张", targets.len());
        for target in &targets {
            let c = match target {
                Some(iface) => client.with_interface(iface),
                None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
            };
            let label = target
                .as_ref()
                .map(|i| format!("{} {}", i.name, i.ip_str()))
                .unwrap_or_else(|| "默认".into());
            let acct = match target {
                Some(iface) => cfg.account_for(Some(&iface.name), Some(&iface.ip_str())),
                None => cfg.account_for(None, None),
            };
            let acct_label = if acct.free {
                "免费区域（免登录）".to_string()
            } else if acct.user.is_empty() {
                "未配置".into()
            } else {
                acct.user.clone()
            };
            println!("[{label}] 账号: {acct_label}");
            println!("[{label}] 外网: {}", if c.internet_ok(5) { "✅ 通" } else { "❌ 不通" });
            if let Some(i) = c.online_info() {
                if i.online {
                    println!(
                        "[{label}] 会话: {user} @{ip} · {product} · {min} 分钟",
                        user = i.user_name,
                        ip = i.online_ip,
                        product = i.product,
                        min = i.sum_seconds / 60
                    );
                    println!(
                        "[{label}] 流量: ↑{} ↓{} · 余额 {} 元",
                        human_bytes(i.bytes_out),
                        human_bytes(i.bytes_in),
                        i.balance
                    );
                } else {
                    println!("[{label}] 会话: 未登录");
                }
            }
        }
        return true;
    }

    if args.iter().any(|a| a == "devices") {
        let Some(pwd) = cfg.resolve_password() else {
            eprintln!("取不到密码：config.json 的 password 为空，或钥匙串没有该条目");
            return true;
        };
        match selfservice::fetch_devices(&cfg.self_service_base(), &cfg.user, &pwd) {
            Ok(list) => {
                println!("在线设备 {} 台", list.len());
                for d in list {
                    println!("{}  {}  {}", d.ip, d.mac, d.online_at);
                }
            }
            Err(e) => println!("查询失败: {e}"),
        }
        return true;
    }

    if args.iter().any(|a| a == "login") {
        for target in cli_targets(&cfg) {
            let c = match &target {
                Some(iface) => client.with_interface(iface),
                None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
            };
            let label = target
                .as_ref()
                .map(|i| format!("{} {}", i.name, i.ip_str()))
                .unwrap_or_else(|| "默认".into());
            let acct = match &target {
                Some(iface) => cfg.account_for(Some(&iface.name), Some(&iface.ip_str())),
                None => cfg.account_for(None, None),
            };
            if acct.free {
                println!("[{label}] 免登录（免费区域），无需登录");
                continue;
            }
            let Some(pwd) = acct.password.as_deref() else {
                println!("❌ [{label}] 未配置账号或密码（免费区域可在菜单「网卡账号」里设为免登录）");
                continue;
            };
            match c.login(&acct.user, pwd, cfg.compat_md5()) {
                Ok(o) if o.ok => println!("✅ [{label}] {}", o.message),
                Ok(o) => println!("❌ [{label}] {}", o.describe()),
                Err(e) => println!("❌ [{label}] {e}"),
            }
        }
        return true;
    }

    if let Some(pos) = args.iter().position(|a| a == "set-interval") {
        let Some(raw) = args.get(pos + 1) else {
            eprintln!("用法: set-interval <秒>");
            return true;
        };
        let Ok(secs) = raw.parse::<u64>() else {
            eprintln!("不是合法数字: {raw}");
            return true;
        };
        let mut cfg = cfg;
        cfg.interval = secs.clamp(5, 3600);
        let target = path.unwrap_or_else(Config::default_path);
        match cfg.save(&target) {
            Ok(()) => println!("已设置检测间隔 {} 秒 -> {}", cfg.interval, target.display()),
            Err(e) => println!("失败: {e}"),
        }
        return true;
    }

    if args.iter().any(|a| a == "params") {
        let Some(pwd) = cfg.resolve_password() else {
            eprintln!("取不到密码");
            return true;
        };
        match client.get_challenge(&cfg.user) {
            Ok(ch) => {
                let hmd5 = if cfg.compat_md5() {
                    crypt::md5_concat_hex(&pwd, &ch.token)
                } else {
                    crypt::hmac_md5_hex(&ch.token, &pwd)
                };
                let info = crypt::build_info(&cfg.user, &pwd, &ch.client_ip, &cfg.ac_id, &ch.token);
                let chksum = crypt::build_chksum(
                    &ch.token,
                    &cfg.user,
                    &hmd5,
                    &cfg.ac_id,
                    &ch.client_ip,
                    "200",
                    "1",
                    &info,
                );
                println!("token  {}", ch.token);
                println!("ip     {}", ch.client_ip);
                println!("hmd5   {hmd5}");
                println!("info   {info}");
                println!("chksum {chksum}");
            }
            Err(e) => println!("challenge 失败: {e}"),
        }
        return true;
    }

    if let Some(pos) = args.iter().position(|a| a == "save-password") {
        let svc = args
            .get(pos + 1)
            .cloned()
            .unwrap_or_else(|| "jlau-srun".into());
        let mut buf = String::new();
        eprint!("校园网密码: ");
        let _ = std::io::stderr().flush();
        if std::io::stdin().read_line(&mut buf).is_err() {
            eprintln!("读取密码失败");
            return true;
        }
        let pwd = buf.trim_end_matches(['\n', '\r']).to_string();
        match config::keychain_save(&svc, &cfg.user, &pwd) {
            Ok(()) => println!("已写入钥匙串: service={svc} account={}", cfg.user),
            Err(e) => println!("写入失败: {e}"),
        }
        return true;
    }

    false
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cli_mode(&args) {
        return;
    }
    let _ = platform::log_status("程序启动");

    // Linux：muda / tray-icon 的 GTK 后端必须在建菜单前由主线程自己 init，
    // 否则 resumed() 里 build_menu() 会 panic「GTK has not been initialized」。
    if let Err(e) = platform::init_gui() {
        eprintln!("{e}");
        let _ = platform::log_status(&e);
        // 没有可用的 GTK/显示时托盘必然建不起来，直接退出，
        // 别让 muda 在 resumed() 里带着 panic 收场。
        std::process::exit(1);
    }

    let (cfg, cfg_path) = Config::load_or_default();

    #[allow(unused_mut)]
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let event_loop = builder.build().expect("创建事件循环失败");

    let proxy = event_loop.create_proxy();

    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event.id().0.clone()));
    }));

    let (update_tx, update_rx) = mpsc::channel::<Update>();
    let fwd_proxy = proxy.clone();
    std::thread::spawn(move || {
        while let Ok(u) = update_rx.recv() {
            if fwd_proxy.send_event(UserEvent::Update(Box::new(u))).is_err() {
                break;
            }
        }
    });

    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
    monitor::spawn(cfg.clone(), cfg_path.clone(), update_tx, cmd_rx);

    let mut app = App::new(cfg, cfg_path, cmd_tx, proxy);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("事件循环异常: {e}");
    }
}
