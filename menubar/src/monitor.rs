//! 后台监控线程：多网卡断网检测 + 自动登录

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::net::{self, Interface};
use crate::srun::{OnlineInfo, SrunClient};

#[derive(Debug, Clone)]
pub enum Command {
    CheckNow,
    LoginNow,
    /// 只对指定 IP 的网卡发起登录
    LoginIface(String),
    Logout,
    /// 只下线指定 IP 的网卡
    LogoutIface(String),
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// 正在检测
    Checking,
    /// 在线
    Online,
    /// 离线（含原因）
    Offline,
    /// 检测到离线，正在登录
    LoggingIn,
    /// 登录成功
    LoggedIn,
    /// 出错
    Error,
    /// 没配置账号
    Unconfigured,
}

/// 单张网卡的观测结果
#[derive(Debug, Clone)]
pub struct InterfaceState {
    /// 网卡名（如 en0 / eth0）；回环测试或发现失败时为「默认」
    pub name: String,
    /// 网卡 IPv4；未知时为空
    pub ip: String,
    pub status: Status,
    pub detail: String,
    pub info: Option<OnlineInfo>,
}

impl InterfaceState {
    pub fn key(&self) -> String {
        if self.ip.is_empty() {
            self.name.clone()
        } else {
            self.ip.clone()
        }
    }

    /// 网卡状态的短标签（在线 / 离线 / 登录中 / 异常 …）
    pub fn short_status(&self) -> &'static str {
        match self.status {
            Status::Online | Status::LoggedIn => "在线",
            Status::Offline => "离线",
            Status::LoggingIn => "登录中",
            Status::Error => "异常",
            Status::Checking => "检测中",
            Status::Unconfigured => "未配置",
        }
    }

    /// 菜单里的一行，如 `en0 · 10.7.131.216 · 在线`
    pub fn summary(&self) -> String {
        let where_ = if self.ip.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.ip)
        };
        format!("{where_} · {}", self.short_status())
    }
}

#[derive(Debug, Clone)]
pub struct Update {
    pub status: Status,
    pub detail: String,
    pub info: Option<OnlineInfo>,
    /// 每张网卡的状态，供菜单按网卡展示/操作
    pub interfaces: Vec<InterfaceState>,
    pub checked_at: Option<Instant>,
    pub config_path: Option<PathBuf>,
    pub config: Option<Config>,
}

impl Update {
    pub fn new(status: Status, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
            info: None,
            interfaces: Vec::new(),
            checked_at: Some(Instant::now()),
            config_path: None,
            config: None,
        }
    }
}

pub fn spawn(cfg: Config, cfg_path: Option<PathBuf>, tx: Sender<Update>, rx: Receiver<Command>) {
    std::thread::Builder::new()
        .name("jlau-monitor".into())
        .spawn(move || run(cfg, cfg_path, tx, rx))
        .expect("启动监控线程失败");
}

fn reload_config(cfg: &mut Config, cfg_path: &mut Option<PathBuf>, client: &mut SrunClient, tx: &Sender<Update>) -> bool {
    let source = cfg_path.clone().filter(|p| p.exists()).or_else(Config::locate);
    if let Some(path) = source {
        match Config::load(&path) {
            Ok(fresh) => {
                let changed = *cfg != fresh || cfg_path.as_ref() != Some(&path);
                if fresh.portal != cfg.portal || fresh.ac_id != cfg.ac_id {
                    *client = SrunClient::new(&fresh.portal, &fresh.ac_id, 12);
                }
                *cfg = fresh;
                *cfg_path = Some(path.clone());
                if changed {
                    let mut update = Update::new(Status::Checking, "配置已读取");
                    update.config = Some(cfg.clone());
                    update.config_path = Some(path);
                    let _ = tx.send(update);
                }
            }
            Err(_) => {
                let _ = crate::platform::log_status("读取配置失败，请检查 JSON 格式和文件权限");
                let _ = tx.send(Update::new(Status::Error, "配置读取失败，请检查 JSON 格式和文件权限"));
                return false;
            }
        }
    }
    true
}

enum CycleMode {
    /// 常规检测：外网通就算在线，不通则按 auto_login 自动登录
    Check,
    /// 所有网卡都强制执行一次登录
    ForceLogin,
    /// 只强制登录指定网卡，其余按常规检测
    ForceLoginOne(String),
    /// 全部网卡下线
    LogoutAll,
    /// 只下线指定网卡，其余按常规检测
    LogoutOne(String),
}

fn targets_for(cfg: &Config) -> Vec<Option<Interface>> {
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

fn target_key(iface: Option<&Interface>) -> String {
    match iface {
        Some(i) => i.ip.to_string(),
        None => "默认".to_string(),
    }
}

fn login_state(client: &SrunClient, cfg: &Config) -> InterfaceState {
    let iface = client.bind_interface();
    let name = iface.map(|i| i.name.clone()).unwrap_or_else(|| "默认".into());
    let ip = iface.map(|i| i.ip.to_string()).unwrap_or_default();
    let pwd = cfg.resolve_password().unwrap_or_default();
    match client.login(&cfg.user, &pwd, cfg.compat_md5()) {
        Ok(outcome) if outcome.ok => {
            let info = client.online_info();
            let detail = if outcome.message.is_empty() {
                "✅ 登录成功".into()
            } else {
                format!("✅ {}", outcome.message)
            };
            InterfaceState {
                name,
                ip,
                status: Status::LoggedIn,
                detail,
                info,
            }
        }
        Ok(outcome) => InterfaceState {
            name,
            ip,
            status: Status::Error,
            detail: format!("❌ 登录失败: {}", outcome.describe()),
            info: None,
        },
        Err(e) => InterfaceState {
            name,
            ip,
            status: Status::Error,
            detail: format!("❌ 登录失败: {e}"),
            info: None,
        },
    }
}

fn cfg_pwd(cfg: &Config) -> Option<String> {
    cfg.resolve_password()
}


fn logout_state(client: &SrunClient, iface: Option<&Interface>) -> (InterfaceState, bool) {
    let name = iface.map(|i| i.name.clone()).unwrap_or_else(|| "默认".into());
    let ip = iface.map(|i| i.ip.to_string()).unwrap_or_default();
    match client.logout("") {
        Ok(message) => (
            InterfaceState {
                name,
                ip,
                status: Status::Offline,
                detail: format!("{message}，自动登录已暂停"),
                info: None,
            },
            true,
        ),
        Err(e) => (
            InterfaceState {
                name,
                ip,
                status: Status::Error,
                detail: format!("下线失败: {e}"),
                info: None,
            },
            false,
        ),
    }
}

fn check_one(
    client: &SrunClient,
    cfg: &Config,
    iface: Option<&Interface>,
    held: &HashSet<String>,
    force_login: bool,
) -> InterfaceState {
    let name = iface.map(|i| i.name.clone()).unwrap_or_else(|| "默认".into());
    let ip = iface.map(|i| i.ip.to_string()).unwrap_or_default();
    let key = target_key(iface);

    if force_login {
        if cfg.user.is_empty() || cfg_pwd(cfg).is_none() {
            return InterfaceState {
                name,
                ip,
                status: Status::Unconfigured,
                detail: "未配置账号或密码".into(),
                info: None,
            };
        }
        return login_state(client, cfg);
    }

    if client.internet_ok(4) {
        let info = client.online_info();
        return InterfaceState {
            name,
            ip,
            status: Status::Online,
            detail: "在线".into(),
            info,
        };
    }

    if held.contains(&key) {
        return InterfaceState {
            name,
            ip,
            status: Status::Offline,
            detail: "已下线，自动登录已暂停".into(),
            info: None,
        };
    }

    if cfg.auto_login && !cfg.user.is_empty() && cfg_pwd(cfg).is_some() {
        return login_state(client, cfg);
    }

    InterfaceState {
        name,
        ip,
        status: Status::Offline,
        detail: if cfg.user.is_empty() || cfg_pwd(cfg).is_none() {
            "未配置账号".into()
        } else {
            "已断网".into()
        },
        info: None,
    }
}

fn run_cycle(cfg: &Config, held: &mut HashSet<String>, mode: CycleMode) -> Vec<InterfaceState> {
    let base = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
    let targets = targets_for(cfg);
    let mut states = Vec::with_capacity(targets.len());

    for target in &targets {
        let key = target_key(target.as_ref());
        let client = match target {
            Some(iface) => base.with_interface(iface),
            None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
        };

        match &mode {
            CycleMode::LogoutAll => {
                let (state, ok) = logout_state(&client, target.as_ref());
                if ok {
                    held.insert(key);
                }
                states.push(state);
            }
            CycleMode::LogoutOne(who) if who == &key => {
                let (state, ok) = logout_state(&client, target.as_ref());
                if ok {
                    held.insert(key);
                }
                states.push(state);
            }
            CycleMode::ForceLogin => {
                if cfg.user.is_empty() || cfg_pwd(cfg).is_none() {
                    states.push(InterfaceState {
                        name: target.as_ref().map(|i| i.name.clone()).unwrap_or_else(|| "默认".into()),
                        ip: target.as_ref().map(|i| i.ip.to_string()).unwrap_or_default(),
                        status: Status::Unconfigured,
                        detail: "未配置账号或密码".into(),
                        info: None,
                    });
                } else {
                    states.push(login_state(&client, cfg));
                }
            }
            CycleMode::ForceLoginOne(who) => {
                let force = who == &key;
                states.push(check_one(&client, cfg, target.as_ref(), held, force));
            }
            CycleMode::Check | CycleMode::LogoutOne(_) => {
                states.push(check_one(&client, cfg, target.as_ref(), held, false));
            }
        }
    }
    states
}

fn summarize(states: &[InterfaceState]) -> (Status, String, Option<OnlineInfo>) {
    if states.is_empty() {
        return (Status::Error, "未发现可用网卡".into(), None);
    }
    let total = states.len();
    let online: Vec<&InterfaceState> = states
        .iter()
        .filter(|s| matches!(s.status, Status::Online | Status::LoggedIn))
        .collect();
    let info = online.iter().find_map(|s| s.info.clone());

    if !online.is_empty() {
        let all_logged_in = online.len() == total && states.iter().all(|s| s.status == Status::LoggedIn);
        let status = if all_logged_in {
            Status::LoggedIn
        } else {
            Status::Online
        };
        let detail = if total == 1 {
            states[0].detail.clone()
        } else {
            format!("{}/{} 张网卡在线", online.len(), total)
        };
        return (status, detail, info);
    }

    let first_error = states.iter().find(|s| matches!(s.status, Status::Error | Status::Unconfigured));
    if let Some(err) = first_error {
        let detail = if total == 1 {
            err.detail.clone()
        } else {
            format!("{}: {}", err.name, err.detail)
        };
        return (err.status.clone(), detail, None);
    }

    let detail = if total == 1 {
        states[0].detail.clone()
    } else {
        "全部网卡离线".into()
    };
    (Status::Offline, detail, None)
}

fn configured(cfg: &Config) -> bool {
    !cfg.user.is_empty() && cfg.resolve_password().is_some()
}

fn emit_cycle(cfg: &Config, cfg_path: &Option<PathBuf>, states: Vec<InterfaceState>, tx: &Sender<Update>) {
    let (status, detail, info) = summarize(&states);
    let mut u = Update::new(status, detail);
    u.info = info;
    u.interfaces = states;
    u.config_path = cfg_path.clone();
    if !configured(cfg) {
        let mut u = Update::new(Status::Unconfigured, "未配置账号，见 config.json");
        u.config_path = cfg_path.clone();
        let _ = tx.send(u);
        return;
    }
    let _ = tx.send(u);
}

fn run(mut cfg: Config, mut cfg_path: Option<PathBuf>, tx: Sender<Update>, rx: Receiver<Command>) {
    let mut client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
    let mut next_check = Instant::now();
    // 手动下线后暂停自动登录，直到用户点「立即登录」。
    let mut held: HashSet<String> = HashSet::new();

    loop {
        // 间隔每轮重算，菜单里改完立即生效
        let interval = Duration::from_secs(cfg.interval.clamp(5, 3600));
        // 等待到下一次检测，其间响应菜单命令
        let now = Instant::now();
        let wait = next_check.saturating_duration_since(now);

        match rx.recv_timeout(wait) {
            Ok(Command::Quit) => return,
            Ok(Command::CheckNow) => {
                next_check = Instant::now();
                continue;
            }
            Ok(Command::LoginNow) => {
                if !reload_config(&mut cfg, &mut cfg_path, &mut client, &tx) {
                    next_check = Instant::now() + interval;
                    continue;
                }
                if !configured(&cfg) {
                    let mut u = Update::new(Status::Unconfigured, "未配置账号，见 config.json");
                    u.config_path = cfg_path.clone();
                    let _ = tx.send(u);
                    next_check = Instant::now() + interval;
                    continue;
                }
                held.clear();
                let _ = tx.send(Update::new(Status::LoggingIn, "正在登录…"));
                let states = run_cycle(&cfg, &mut held, CycleMode::ForceLogin);
                emit_cycle(&cfg, &cfg_path, states, &tx);
                next_check = Instant::now() + interval;
                continue;
            }
            Ok(Command::LoginIface(ip)) => {
                if !reload_config(&mut cfg, &mut cfg_path, &mut client, &tx) {
                    next_check = Instant::now() + interval;
                    continue;
                }
                held.remove(&ip);
                let states = run_cycle(&cfg, &mut held, CycleMode::ForceLoginOne(ip));
                emit_cycle(&cfg, &cfg_path, states, &tx);
                next_check = Instant::now() + interval;
                continue;
            }
            Ok(Command::Logout) => {
                if !reload_config(&mut cfg, &mut cfg_path, &mut client, &tx) {
                    next_check = Instant::now() + interval;
                    continue;
                }
                let states = run_cycle(&cfg, &mut held, CycleMode::LogoutAll);
                emit_cycle(&cfg, &cfg_path, states, &tx);
                next_check = Instant::now() + interval;
                continue;
            }
            Ok(Command::LogoutIface(ip)) => {
                if !reload_config(&mut cfg, &mut cfg_path, &mut client, &tx) {
                    next_check = Instant::now() + interval;
                    continue;
                }
                let states = run_cycle(&cfg, &mut held, CycleMode::LogoutOne(ip));
                emit_cycle(&cfg, &cfg_path, states, &tx);
                next_check = Instant::now() + interval;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => { /* 到点检测 */ }
            Err(RecvTimeoutError::Disconnected) => return,
        }

        next_check = Instant::now() + interval;

        if !reload_config(&mut cfg, &mut cfg_path, &mut client, &tx) {
            continue;
        }
        if !configured(&cfg) {
            let mut u = Update::new(Status::Unconfigured, "未配置账号，见 config.json");
            u.config_path = cfg_path.clone();
            let _ = tx.send(u);
            continue;
        }

        let _ = tx.send(Update::new(Status::Checking, "正在检测网络…"));
        let states = run_cycle(&cfg, &mut held, CycleMode::Check);
        emit_cycle(&cfg, &cfg_path, states, &tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn state(name: &str, status: Status, detail: &str) -> InterfaceState {
        InterfaceState {
            name: name.into(),
            ip: format!("10.0.0.{}", name.len()),
            status,
            detail: detail.into(),
            info: None,
        }
    }

    #[test]
    fn reloads_configuration_after_starting_unconfigured() {
        let dir = std::env::temp_dir().join(format!("jlau-config-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut cfg = Config::default();
        cfg.save(&path).unwrap();
        let mut source = Some(path.clone());
        let mut client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
        let (tx, rx) = mpsc::channel();
        let mut saved = cfg.clone();
        saved.user = "test-user".into();
        saved.password = "test-password".into();
        saved.save(&path).unwrap();

        assert!(reload_config(&mut cfg, &mut source, &mut client, &tx));
        assert!(configured(&cfg));
        let update = rx.try_recv().unwrap();
        assert_eq!(update.config.unwrap().user, "test-user");
        assert_eq!(update.config_path, Some(path));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn summarizes_multiple_interfaces() {
        let states = vec![
            state("en0", Status::Online, "在线"),
            state("en1", Status::Online, "在线"),
        ];
        let (status, detail, _) = summarize(&states);
        assert_eq!(status, Status::Online);
        assert_eq!(detail, "2/2 张网卡在线");

        let states = vec![
            state("en0", Status::Online, "在线"),
            state("en1", Status::Error, "❌ 登录失败"),
        ];
        let (status, detail, _) = summarize(&states);
        assert_eq!(status, Status::Online);
        assert_eq!(detail, "1/2 张网卡在线");

        let states = vec![
            state("en0", Status::Offline, "已断网"),
            state("en1", Status::Error, "❌ 登录失败"),
        ];
        let (status, detail, _) = summarize(&states);
        assert_eq!(status, Status::Error);
        assert_eq!(detail, "en1: ❌ 登录失败");
    }
}
