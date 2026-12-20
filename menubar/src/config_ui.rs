//! 浏览器里的可视化配置页：自动发现网卡，每张网卡可单独填账号或设为免费区域。
//!
//! 只监听 127.0.0.1 随机端口，带随机 token；保存后写回 config.json
//! 并通知监控线程立即重读。

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::config::{Config, InterfaceAccount};
use crate::monitor::Command;
use crate::net;
use crate::platform;

struct Ctx {
    path: PathBuf,
    token: String,
    cmd_tx: Sender<Command>,
}

struct Shared {
    port: u16,
    token: String,
    ctx: Arc<Mutex<Ctx>>,
}

fn shared() -> &'static Mutex<Option<Shared>> {
    static SHARED: OnceLock<Mutex<Option<Shared>>> = OnceLock::new();
    SHARED.get_or_init(|| Mutex::new(None))
}

/// 启动（或复用）本地配置页并在默认浏览器打开。重复调用只更新配置路径并重新开页。
pub fn open(path: &Path, cmd_tx: Sender<Command>) -> Result<(), String> {
    let (port, token) = ensure_server(path, cmd_tx)?;
    platform::open_url(&format!("http://127.0.0.1:{port}/?token={token}"))
}

fn ensure_server(path: &Path, cmd_tx: Sender<Command>) -> Result<(u16, String), String> {
    let mut guard = shared()
        .lock()
        .map_err(|_| "配置页服务不可用".to_string())?;
    if let Some(shared) = guard.as_ref() {
        if let Ok(mut ctx) = shared.ctx.lock() {
            ctx.path = path.to_path_buf();
            ctx.cmd_tx = cmd_tx;
        }
        return Ok((shared.port, shared.token.clone()));
    }
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("启动本地配置页失败: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("启动本地配置页失败: {e}"))?
        .port();
    let token = random_token();
    let ctx = Arc::new(Mutex::new(Ctx {
        path: path.to_path_buf(),
        token: token.clone(),
        cmd_tx,
    }));
    let bg = ctx.clone();
    std::thread::Builder::new()
        .name("jlau-config-ui".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let ctx = bg.clone();
                let _ = std::thread::Builder::new()
                    .name("jlau-config-http".into())
                    .spawn(move || handle(stream, ctx));
            }
        })
        .map_err(|e| format!("启动本地配置页线程失败: {e}"))?;
    *guard = Some(Shared { port, token: token.clone(), ctx });
    Ok((port, token))
}

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    format!(
        "{:016x}{:08x}",
        (nanos & 0xffff_ffff_ffff_ffff) as u64,
        (pid ^ (nanos >> 64)) as u32
    )
}

fn handle(mut stream: TcpStream, ctx: Arc<Mutex<Ctx>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Some((method, target, body)) = read_request(&mut stream) else {
        return;
    };
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    let token = query_param(query, "token").unwrap_or_default();
    let Ok(ctx) = ctx.lock() else { return };
    if token != ctx.token {
        respond(
            &mut stream,
            403,
            "application/json; charset=utf-8",
            r#"{"ok":false,"message":"token 无效，请从托盘菜单重新打开配置页"}"#,
        );
        return;
    }
    match (method.as_str(), path) {
        ("GET", "/") => match Config::load(&ctx.path) {
            Ok(cfg) => {
                let html = render_page(&cfg, &ctx.token);
                respond(&mut stream, 200, "text/html; charset=utf-8", &html);
            }
            Err(_) if !ctx.path.exists() => {
                let html = render_page(&Config::default(), &ctx.token);
                respond(&mut stream, 200, "text/html; charset=utf-8", &html);
            }
            Err(e) => {
                let html = render_error(&e);
                respond(&mut stream, 200, "text/html; charset=utf-8", &html);
            }
        },
        ("POST", "/save") => match save_config(&ctx, &body) {
            Ok(message) => {
                let _ = ctx.cmd_tx.send(Command::CheckNow);
                let body = json!({ "ok": true, "message": message }).to_string();
                respond(&mut stream, 200, "application/json; charset=utf-8", &body);
            }
            Err(e) => {
                let body = json!({ "ok": false, "message": e }).to_string();
                respond(&mut stream, 200, "application/json; charset=utf-8", &body);
            }
        },
        ("GET", "/favicon.ico") => respond(&mut stream, 204, "text/plain", ""),
        _ => respond(&mut stream, 404, "text/plain; charset=utf-8", "not found"),
    }
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_bytes(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.lines();
    let mut parts = lines.next()?.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    if content_length > 1024 * 1024 {
        return None;
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
        if body.len() > 1024 * 1024 {
            return None;
        }
    }
    body.truncate(content_length);
    Some((method, target, body))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key).then(|| v.to_string())
    })
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn save_config(ctx: &Ctx, body: &[u8]) -> Result<String, String> {
    let value: Value = serde_json::from_slice(body).map_err(|e| format!("请求格式错误: {e}"))?;
    let mut cfg = if ctx.path.exists() {
        Config::load(&ctx.path)?
    } else {
        Config::default()
    };
    cfg.user = value
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    cfg.password = value
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut map = BTreeMap::new();
    if let Some(items) = value.get("interfaces").and_then(Value::as_array) {
        for item in items {
            let key = item
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if key.is_empty() {
                continue;
            }
            let user = item
                .get("user")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let password = item
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let free = item.get("mode").and_then(Value::as_str) == Some("free");
            // 自动登录且账号留空 = 使用全局账号，不必写入条目
            if !free && user.is_empty() {
                continue;
            }
            map.insert(
                key.to_string(),
                InterfaceAccount {
                    user,
                    password,
                    mode: if free { "free".to_string() } else { String::new() },
                },
            );
        }
    }
    cfg.interface_accounts = map;
    cfg.save(&ctx.path)?;
    Ok("已保存，正在按新配置检测…".into())
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn entry_for<'a>(cfg: &'a Config, name: &str, ip: &str) -> Option<&'a InterfaceAccount> {
    cfg.interface_accounts
        .get(name)
        .or_else(|| cfg.interface_accounts.get(ip))
}

fn render_card(ordinal: &str, key: &str, title: &str, ip: &str, entry: Option<&InterfaceAccount>, note: &str) -> String {
    let free = entry.map(InterfaceAccount::is_free).unwrap_or(false);
    let user = entry.map(|e| e.user.as_str()).unwrap_or("");
    let password = entry.map(|e| e.password.as_str()).unwrap_or("");
    let checked_free = if free { "checked" } else { "" };
    let checked_auto = if free { "" } else { "checked" };
    let dim = if free { " creds-dim" } else { "" };
    let ip_html = if ip.is_empty() {
        String::new()
    } else {
        format!(r#" <span class="ip">{}</span>"#, esc(ip))
    };
    let note_html = if note.is_empty() {
        String::new()
    } else {
        format!(r#" <span class="warn">{}</span>"#, esc(note))
    };
    let radio_name = format!("mode_{}", esc(key));
    format!(
        r#"<section class="card" data-key="{key}">
  <div class="card-head">
    <div class="iface-title"><span class="badge">{ordinal}</span> <code>{title}</code>{ip_html}{note_html}</div>
    <div class="modes">
      <label><input type="radio" class="f-mode" name="{radio_name}" value="auto" {checked_auto}> 自动登录</label>
      <label><input type="radio" class="f-mode" name="{radio_name}" value="free" {checked_free}> 免登录（免费区域）</label>
    </div>
  </div>
  <p class="hint">免费区域：不用填账号，填了也不影响——保存后这张网卡只检测外网连通性，不发起认证。自动登录时账号留空则使用上方默认账号。</p>
  <div class="row creds{dim}">
    <label>账号 <input class="f-user" autocomplete="off" value="{user}" placeholder="留空使用默认账号"></label>
    <label>密码 <input class="f-pass" type="password" autocomplete="new-password" value="{password}" placeholder="免费区域可不填"></label>
  </div>
</section>"#,
        key = esc(key),
        ordinal = esc(ordinal),
        title = esc(title),
        ip_html = ip_html,
        note_html = note_html,
        radio_name = radio_name,
        checked_auto = checked_auto,
        checked_free = checked_free,
        dim = dim,
        user = esc(user),
        password = esc(password),
    )
}

fn render_page(cfg: &Config, token: &str) -> String {
    let found = net::order_interfaces(net::list_interfaces(), net::default_local_ip(&cfg.portal));
    let mut cards = String::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut seen_ips: HashSet<String> = HashSet::new();

    for (idx, iface) in found.iter().enumerate() {
        seen_names.insert(iface.name.clone());
        let ip = iface.ip_str();
        seen_ips.insert(ip.clone());
        let entry = entry_for(cfg, &iface.name, &ip);
        cards.push_str(&render_card(
            &format!("网卡 {}", idx + 1),
            &iface.name,
            &iface.name,
            &ip,
            entry,
            "",
        ));
    }

    // 已保存但当前没出现的网卡：保留配置，避免换接口/拔网线后丢账号
    for (key, entry) in &cfg.interface_accounts {
        if seen_names.contains(key) || seen_ips.contains(key) {
            continue;
        }
        let title = if key.chars().all(|c| c.is_ascii_digit() || c == '.') {
            format!("{key}（按 IP 匹配）")
        } else {
            key.clone()
        };
        cards.push_str(&render_card(
            "已保存",
            key,
            &title,
            "",
            Some(entry),
            "当前未发现",
        ));
    }

    if cards.is_empty() {
        cards.push_str(
            r#"<p class="empty">当前没有发现可用的 IPv4 网卡。插上网络后刷新本页，或直接在下方保存默认账号。</p>"#,
        );
    }

    let count = found.len().to_string();
    PAGE.replace("__TOKEN__", &esc(token))
        .replace("__GLOBAL_USER__", &esc(&cfg.user))
        .replace("__GLOBAL_PASS__", &esc(&cfg.password))
        .replace("__NIC_COUNT__", &count)
        .replace("__CARDS__", &cards)
}

fn render_error(err: &str) -> String {
    format!(
        r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>JLAU 校园网 · 配置读取失败</title>
<style>body{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","Noto Sans SC",sans-serif;max-width:720px;margin:48px auto;padding:0 16px;line-height:1.6}}code{{background:#f2f3f5;padding:2px 6px;border-radius:4px}}</style>
</head><body><h1>配置读取失败</h1><p>配置文件存在但无法解析，为避免覆盖原文件，本页不提供保存：</p><p><code>{}</code></p><p>请先手动修复配置文件，再重新打开本页。</p></body></html>"#,
        esc(err)
    )
}

const PAGE: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>JLAU 校园网 · 配置</title>
<style>
  :root { color-scheme: light dark; --bg:#f5f6f8; --card:#ffffff; --text:#1f2329; --muted:#646a73; --line:#dee0e3; --accent:#1664ff; --ok:#1f9d55; --warn:#c2410c; --input:#ffffff; }
  @media (prefers-color-scheme: dark) {
    :root { --bg:#17181a; --card:#232428; --text:#e8eaed; --muted:#9aa0a6; --line:#3a3c42; --accent:#4d8dff; --input:#1b1c20; }
  }
  * { box-sizing: border-box; }
  body { margin:0; background:var(--bg); color:var(--text); font: 15px/1.55 -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans SC", "Microsoft YaHei", sans-serif; }
  main { max-width: 860px; margin: 32px auto 64px; padding: 0 16px; }
  h1 { font-size: 22px; margin: 0 0 6px; }
  h2 { font-size: 16px; margin: 26px 0 10px; display:flex; align-items:center; gap:8px; }
  .sub, .hint { color: var(--muted); font-size: 13px; margin: 0 0 8px; }
  .tag { font-size: 12px; font-weight: 400; color: var(--muted); border:1px solid var(--line); border-radius:999px; padding:1px 8px; }
  .global, .card { background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 16px; margin-bottom: 14px; }
  .card-head { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:10px 18px; margin-bottom: 8px; }
  .iface-title { font-size: 15px; font-weight: 600; }
  .iface-title code { font-size: 13px; font-weight: 500; background: color-mix(in srgb, var(--accent) 10%, transparent); padding: 2px 6px; border-radius: 5px; }
  .badge { display:inline-block; font-size:12px; font-weight:600; color:#fff; background:var(--accent); border-radius:6px; padding:2px 7px; margin-right:4px; }
  .ip { color: var(--muted); font-weight: 400; font-size: 13px; }
  .warn { color: var(--warn); font-weight: 400; font-size: 12px; }
  .modes { display:flex; gap:14px; flex-wrap:wrap; font-size: 14px; }
  .modes label { display:flex; align-items:center; gap:5px; cursor:pointer; }
  .row { display:grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  @media (max-width: 600px) { .row { grid-template-columns: 1fr; } }
  label { display:flex; flex-direction:column; gap:4px; font-size: 13px; color: var(--muted); }
  input[type=text], input[type=password] { width:100%; padding:8px 10px; border:1px solid var(--line); border-radius:8px; background:var(--input); color:var(--text); font-size:15px; }
  .creds { transition: opacity .15s; }
  .creds-dim { opacity:.45; }
  .actions { display:flex; align-items:center; gap:14px; margin-top: 20px; }
  button { background:var(--accent); color:#fff; border:0; border-radius:8px; padding:10px 22px; font-size:15px; font-weight:600; cursor:pointer; }
  button:disabled { opacity:.55; cursor:default; }
  #msg { font-size: 14px; color: var(--muted); }
  #msg.ok { color: var(--ok); }
  #msg.err { color: var(--warn); }
  .empty { color: var(--muted); padding: 14px; border:1px dashed var(--line); border-radius:12px; }
</style>
</head>
<body>
<main>
  <h1>JLAU 校园网配置</h1>
  <p class="sub">自动发现当前网卡，每张网卡可以单独填账号，或设为免费区域（免登录）。保存后立即生效并触发一次检测。</p>
  <form id="form" autocomplete="off">
    <section class="global">
      <h2 style="margin:0 0 6px">默认账号 <span class="tag">可选</span></h2>
      <p class="hint">未单独填写的网卡会使用这里的账号；免费区域网卡不需要账号，填不填都不影响。</p>
      <div class="row">
        <label>账号 <input id="g-user" type="text" value="__GLOBAL_USER__" placeholder="学号"></label>
        <label>密码 <input id="g-pass" type="password" value="__GLOBAL_PASS__" placeholder="密码"></label>
      </div>
    </section>
    <h2>网卡 <span class="tag">__NIC_COUNT__ 张</span></h2>
    __CARDS__
    <div class="actions">
      <button type="button" id="save">保存并应用</button>
      <span id="msg"></span>
    </div>
  </form>
</main>
<script>
const TOKEN = "__TOKEN__";
function syncCard(card) {
  const free = card.querySelector('.f-mode[value=free]').checked;
  card.querySelector('.creds').classList.toggle('creds-dim', free);
}
document.querySelectorAll('.card').forEach(function (card) {
  card.querySelectorAll('.f-mode').forEach(function (radio) {
    radio.addEventListener('change', function () { syncCard(card); });
  });
  syncCard(card);
});
async function save() {
  const btn = document.getElementById('save');
  const msg = document.getElementById('msg');
  btn.disabled = true;
  msg.className = '';
  msg.textContent = '正在保存…';
  const payload = {
    user: document.getElementById('g-user').value.trim(),
    password: document.getElementById('g-pass').value,
    interfaces: []
  };
  document.querySelectorAll('.card').forEach(function (card) {
    payload.interfaces.push({
      key: card.dataset.key,
      user: card.querySelector('.f-user').value.trim(),
      password: card.querySelector('.f-pass').value,
      mode: card.querySelector('.f-mode:checked').value
    });
  });
  try {
    const resp = await fetch('/save?token=' + encodeURIComponent(TOKEN), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    });
    const data = await resp.json();
    if (data.ok) {
      msg.className = 'ok';
      msg.textContent = data.message || '已保存';
    } else {
      throw new Error(data.message || '保存失败');
    }
  } catch (e) {
    msg.className = 'err';
    msg.textContent = '保存失败：' + (e && e.message ? e.message : e);
  } finally {
    btn.disabled = false;
  }
}
document.getElementById('save').addEventListener('click', save);
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn http_once(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jlau-config-ui-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.json")
    }

    #[test]
    fn page_escapes_and_preserves_saved_entries() {
        let mut cfg = Config {
            user: "alice".into(),
            ..Config::default()
        };
        cfg.interface_accounts.insert(
            "bad<key>".into(),
            InterfaceAccount {
                user: "bob".into(),
                password: "p<w".into(),
                mode: "free".into(),
            },
        );
        let html = render_page(&cfg, "tok123");
        assert!(!html.contains("__GLOBAL_USER__"));
        assert!(html.contains("tok123"));
        assert!(html.contains("alice"));
        assert!(!html.contains("bad<key>"));
        assert!(html.contains("bad&lt;key&gt;"));
        assert!(html.contains("p&lt;w"));
        assert!(html.contains("当前未发现"));
    }

    #[test]
    fn save_updates_global_and_per_interface_accounts() {
        let path = temp_path("save");
        let mut initial = Config {
            interval: 120,
            ..Config::default()
        };
        initial.interface_accounts.insert(
            "old0".into(),
            InterfaceAccount {
                user: "old".into(),
                password: "oldpass".into(),
                mode: String::new(),
            },
        );
        initial.save(&path).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let (port, token) = ensure_server(&path, tx).unwrap();
        assert!(port != 0);

        let denied = http_once(
            port,
            "GET /?token=wrong HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        );
        assert!(denied.starts_with("HTTP/1.1 403"));

        let body = r#"{
            "user": "global-u",
            "password": "global-p",
            "interfaces": [
                {"key": "nic0", "user": "nic0-u", "password": "nic0-p", "mode": "auto"},
                {"key": "nic1", "user": "ignored-u", "password": "ignored-p", "mode": "free"},
                {"key": "nic2", "user": "", "password": "", "mode": "auto"}
            ]
        }"#;
        let req = format!(
            "POST /save?token={token} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let saved = http_once(port, &req);
        assert!(saved.contains("\"ok\":true"), "{saved}");

        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.user, "global-u");
        assert_eq!(cfg.password, "global-p");
        assert_eq!(cfg.interval, 120);
        assert_eq!(cfg.interface_accounts.len(), 2);
        assert_eq!(cfg.interface_accounts["nic0"].user, "nic0-u");
        assert_eq!(cfg.interface_accounts["nic0"].password, "nic0-p");
        assert!(cfg.interface_accounts["nic1"].is_free());
        assert_eq!(
            cfg.account_for(Some("nic0"), None).user,
            "nic0-u"
        );
        assert!(cfg.account_for(Some("nic1"), None).free);
        assert!(!cfg.interface_accounts.contains_key("nic2"));
        assert!(!cfg.interface_accounts.contains_key("old0"));
        assert!(matches!(rx.try_recv(), Ok(Command::CheckNow)));

        let page = http_once(
            port,
            &format!("GET /?token={token} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        );
        assert!(page.starts_with("HTTP/1.1 200"));
        assert!(page.contains("nic0"));
        assert!(page.contains("nic1"));
        assert!(page.contains("global-u"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
