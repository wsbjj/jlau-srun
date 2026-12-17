//! jlau-srun：查看在线状态 / 在线设备，立即登录、下线。

use std::process::ExitCode;

use jlau_srun_menubar::config::Config;
use jlau_srun_menubar::format::human_bytes;
use jlau_srun_menubar::srun::{SrunClient, internet_ok};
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

fn cmd_status() -> u8 {
    let (cfg, path) = Config::load_or_default();
    let client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
    let net = internet_ok(5);

    let cfg_label = path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "未找到".into());
    println!("配置    {cfg_label}");
    println!(
        "账号    {}",
        if cfg.user.is_empty() { "(未配置)" } else { &cfg.user }
    );
    println!("外网    {}", if net { "通" } else { "不通" });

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

    if net || online { 0 } else { 1 }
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
    if cfg.user.trim().is_empty() {
        eprintln!("{NO_ACCOUNT}");
        return 1;
    }
    let Some(password) = cfg.resolve_password() else {
        eprintln!("{NO_PASSWORD}");
        return 1;
    };

    let client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
    match client.login(&cfg.user, &password, cfg.compat_md5()) {
        Ok(outcome) if outcome.ok => {
            let message = if outcome.message.is_empty() {
                "登录成功"
            } else {
                &outcome.message
            };
            if outcome.ip.is_empty() {
                println!("{message}");
            } else {
                println!("{message}（{}）", outcome.ip);
            }
            0
        }
        Ok(outcome) => {
            let message = outcome.describe();
            if outcome.ip.is_empty() {
                eprintln!("登录失败：{message}");
            } else {
                eprintln!("登录失败：{message}（{}）", outcome.ip);
            }
            1
        }
        Err(e) => {
            eprintln!("登录失败：{e}");
            1
        }
    }
}

fn cmd_logout() -> u8 {
    let (cfg, _) = Config::load_or_default();
    let client = SrunClient::new(&cfg.portal, &cfg.ac_id, 12);
    match client.logout(&cfg.user) {
        Ok(message) => {
            println!("{message}");
            0
        }
        Err(e) if e == "当前不在线" => {
            println!("{e}");
            0
        }
        Err(e) => {
            eprintln!("下线失败：{e}");
            1
        }
    }
}
