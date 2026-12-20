//! jlau-srun：查看在线状态 / 在线设备，立即登录、下线。

use std::process::ExitCode;

use jlau_srun_menubar::config::Config;
use jlau_srun_menubar::format::human_bytes;
use jlau_srun_menubar::net;
use jlau_srun_menubar::srun::SrunClient;
use jlau_srun_menubar::{selfservice, srun};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "\
jlau-srun - 吉林农业大学校园网命令行工具

用法:
  jlau-srun status     查看当前在线状态与外网连通
  jlau-srun devices    查看该账号当前在线的设备
  jlau-srun login      立即登录校园网
  jlau-srun logout     下线（断开当前会话）
  jlau-srun version    显示版本
  jlau-srun help       显示本帮助";

const NO_ACCOUNT: &str = "未配置账号：请在 config.json 填写 user";
const NO_PASSWORD: &str = "取不到密码：config.json 的 password 为空，或系统凭据里没有对应条目";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            println!("{HELP}");
            0
        }
        Some("version" | "-V" | "--version") => {
            println!("{VERSION}");
            0
        }
        Some("status") => cmd_status(),
        Some("devices") => cmd_devices(),
        Some("login") => cmd_login(),
        Some("logout") => cmd_logout(),
        Some(other) => {
            eprintln!("未知命令: {other}\n\n{HELP}");
            2
        }
    };
    ExitCode::from(code)
}

fn targets(cfg: &Config) -> Vec<Option<net::Interface>> {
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

fn target_label(target: &Option<net::Interface>) -> String {
    target
        .as_ref()
        .map(|i| format!("{} · {}", i.name, i.ip_str()))
        .unwrap_or_else(|| "默认路由".into())
}

fn cmd_status() -> u8 {
    let (cfg, path) = Config::load_or_default();

    let cfg_label = path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "未找到".into());
    println!("配置    {cfg_label}");
    println!(
        "账号    {}",
        if cfg.user.is_empty() { "(未配置)" } else { &cfg.user }
    );

    let mut healthy = false;
    let list = targets(&cfg);
    for target in &list {
        let client = match target {
            Some(iface) => SrunClient::new(&cfg.portal, &cfg.ac_id, 12).with_interface(iface),
            None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
        };
        println!("网卡    {}", target_label(target));
        let acct = match target {
            Some(iface) => cfg.account_for(Some(&iface.name), Some(&iface.ip_str())),
            None => cfg.account_for(None, None),
        };
        println!(
            "账号    {}",
            if acct.free {
                "免登录（免费区域）"
            } else if acct.user.is_empty() {
                "未配置"
            } else {
                &acct.user
            }
        );
        let net_ok = client.internet_ok(5);
        println!("外网    {}", if net_ok { "通" } else { "不通" });

        let online = match client.online_info() {
            Some(info) if info.online => {
                print_session(&info);
                true
            }
            Some(_) => {
                println!("状态    未登录");
                false
            }
            None => {
                println!("状态    查询失败（门户无响应）");
                false
            }
        };
        if net_ok || online {
            healthy = true;
        }
        println!();
    }
    if healthy { 0 } else { 1 }
}

fn print_session(info: &srun::OnlineInfo) {
    println!("状态    在线");
    println!("IP      {}", info.online_ip);
    if !info.product.is_empty() {
        println!("套餐    {}", info.product);
    }
    println!("时长    {} 分钟", info.sum_seconds / 60);
    println!(
        "流量    ↑{} ↓{} · 余额 {:.2} 元",
        human_bytes(info.bytes_out),
        human_bytes(info.bytes_in),
        info.balance
    );
}

fn cmd_devices() -> u8 {
    let (cfg, _) = Config::load_or_default();
    if cfg.user.trim().is_empty() {
        eprintln!("{NO_ACCOUNT}");
        return 1;
    }
    let Some(password) = cfg.resolve_password() else {
        eprintln!("{NO_PASSWORD}");
        return 1;
    };

    match selfservice::fetch_devices(&cfg.self_service_base(), &cfg.user, &password) {
        Ok(list) => {
            println!("在线设备 {} 台", list.len());
            for d in &list {
                println!(
                    "  {} · {} · {} · {} · {}",
                    d.ip, d.mac, d.online_at, d.traffic, d.duration
                );
            }
            0
        }
        Err(e) => {
            eprintln!("查询在线设备失败：{e}");
            1
        }
    }
}

fn cmd_login() -> u8 {
    let (cfg, _) = Config::load_or_default();

    let mut all_ok = true;
    for target in &targets(&cfg) {
        let client = match target {
            Some(iface) => SrunClient::new(&cfg.portal, &cfg.ac_id, 12).with_interface(iface),
            None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
        };
        let label = target_label(target);
        let acct = match target {
            Some(iface) => cfg.account_for(Some(&iface.name), Some(&iface.ip_str())),
            None => cfg.account_for(None, None),
        };
        if acct.free {
            println!("[{label}] 免登录（免费区域），无需登录");
            continue;
        }
        if acct.user.is_empty() {
            all_ok = false;
            eprintln!("[{label}] {NO_ACCOUNT}（免费区域可在菜单「网卡账号」里设为免登录）");
            continue;
        }
        let Some(password) = acct.password.as_deref() else {
            all_ok = false;
            eprintln!("[{label}] {NO_PASSWORD}");
            continue;
        };
        match client.login(&acct.user, password, cfg.compat_md5()) {
            Ok(outcome) if outcome.ok => {
                let message = if outcome.message.is_empty() {
                    "登录成功"
                } else {
                    &outcome.message
                };
                if outcome.ip.is_empty() {
                    println!("[{label}] {message}");
                } else {
                    println!("[{label}] {message}（{}）", outcome.ip);
                }
            }
            Ok(outcome) => {
                all_ok = false;
                let message = outcome.describe();
                if outcome.ip.is_empty() {
                    eprintln!("[{label}] 登录失败：{message}");
                } else {
                    eprintln!("[{label}] 登录失败：{message}（{}）", outcome.ip);
                }
            }
            Err(e) => {
                all_ok = false;
                eprintln!("[{label}] 登录失败：{e}");
            }
        }
    }
    if all_ok { 0 } else { 1 }
}

fn cmd_logout() -> u8 {
    let (cfg, _) = Config::load_or_default();
    let mut all_ok = true;
    for target in &targets(&cfg) {
        let client = match target {
            Some(iface) => SrunClient::new(&cfg.portal, &cfg.ac_id, 12).with_interface(iface),
            None => SrunClient::new(&cfg.portal, &cfg.ac_id, 12),
        };
        let label = target_label(target);
        let acct = match target {
            Some(iface) => cfg.account_for(Some(&iface.name), Some(&iface.ip_str())),
            None => cfg.account_for(None, None),
        };
        match client.logout(&acct.user) {
            Ok(message) => println!("[{label}] {message}"),
            Err(e) if e == "当前不在线" => println!("[{label}] {e}"),
            Err(e) => {
                all_ok = false;
                eprintln!("[{label}] 下线失败：{e}");
            }
        }
    }
    if all_ok { 0 } else { 1 }
}
