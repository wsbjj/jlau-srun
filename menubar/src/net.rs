//! 网卡发现与绑定指定网卡的 HTTP GET。
//!
//! 多网卡场景下不能依赖路由表替我们选出口：每张网卡必须
//! 1. 用 `SO_BINDTODEVICE` / `IP_BOUND_IF` 绑定物理接口；
//! 2. 用 `bind()` 绑定该接口的 IPv4 地址。
//!
//! 这样门户返回的 `client_ip` 才是这张网卡的校园网地址，后续 login 的
//! `info` / `chksum` 才能对上账号会话。
//!
//! 门户是明文 HTTP，这里直接用 socket2 手写 HTTP/1.1 GET，避免给 ureq
//! 打补丁；HTTPS 门户仍走 ureq（无法按接口绑定，回退到默认路由）。

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub ip: Ipv4Addr,
}

impl Interface {
    pub fn ip_str(&self) -> String {
        self.ip.to_string()
    }
}

#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// 虚拟/隧道/桥接网卡：它们没有独立的校园网接入资格，自动跳过。
fn is_virtual_name(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "lo",
        "docker",
        "veth",
        "virbr",
        "vmnet",
        "vboxnet",
        "tun",
        "tap",
        "utun",
        "awdl",
        "llw",
        "anpi",
        "gif",
        "stf",
        "bridge",
        "vmenet",
        "pktap",
        "ap",
        "nan",
        "tailscale",
        "zt",
        "wg",
        "dummy",
        "cni",
        "flannel",
        "kube",
        "podman",
    ];
    if name == "br0" || name.starts_with("br-") || name.starts_with("br0.") {
        return true;
    }
    PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_usable_v4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !ip.is_multicast()
}

/// 列出可用 IPv4 网卡（已过滤回环、链路本地、隧道与虚拟网桥）。
pub fn list_interfaces() -> Vec<Interface> {
    let mut found = list_platform();
    found.retain(|it| is_usable_v4(it.ip) && !is_virtual_name(&it.name));
    // 同一接口偶尔会有多个地址（alias），按接口名去重并保留第一个
    let mut out: Vec<Interface> = Vec::new();
    for it in found {
        if !out.iter().any(|x| x.name == it.name) {
            out.push(it);
        }
    }
    out
}

/// 默认路由出口的网卡排最前，其余按名字排序。
pub fn order_interfaces(mut list: Vec<Interface>, preferred_ip: Option<Ipv4Addr>) -> Vec<Interface> {
    list.sort_by(|a, b| {
        let a_pref = Some(a.ip) == preferred_ip;
        let b_pref = Some(b.ip) == preferred_ip;
        b_pref.cmp(&a_pref).then_with(|| a.name.cmp(&b.name))
    });
    list
}

#[cfg(unix)]
fn list_platform() -> Vec<Interface> {
    use std::ffi::CStr;

    let mut out = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs 成功时填充链表，遍历结束用 freeifaddrs 释放。
    unsafe {
        if libc::getifaddrs(&mut ifap) != 0 {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            let flags = ifa.ifa_flags;
            let up = (flags & libc::IFF_UP as u32) != 0;
            let loopback = (flags & libc::IFF_LOOPBACK as u32) != 0;
            let p2p = (flags & libc::IFF_POINTOPOINT as u32) != 0;
            if up && !loopback && !p2p && !ifa.ifa_addr.is_null() {
                let addr = &*ifa.ifa_addr;
                if addr.sa_family as i32 == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes());
                    if is_usable_v4(ip) {
                        let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                        out.push(Interface { name, ip });
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

#[cfg(target_os = "windows")]
fn list_platform() -> Vec<Interface> {
    let script = "Get-NetIPAddress -AddressFamily IPv4 | \
        Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | \
        ForEach-Object { \"$($_.InterfaceAlias)|$($_.IPAddress)\" }";
    let Ok(output) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.trim().splitn(2, '|');
        let (Some(name), Some(ip_raw)) = (parts.next(), parts.next()) else {
            continue;
        };
        if let Ok(ip) = ip_raw.trim().parse::<Ipv4Addr>() {
            out.push(Interface {
                name: name.trim().to_string(),
                ip,
            });
        }
    }
    out
}

#[cfg(not(any(unix, target_os = "windows")))]
fn list_platform() -> Vec<Interface> {
    Vec::new()
}

/// 按 `portal` 地址解析主机名，返回字符串形式（无 scheme、无端口）。
pub fn portal_host(portal: &str) -> Option<&str> {
    let rest = portal
        .strip_prefix("http://")
        .or_else(|| portal.strip_prefix("https://"))?;
    let hostport = rest.split('/').next()?;
    if let Some(rest) = hostport.strip_prefix('[') {
        return rest.split(']').next();
    }
    Some(hostport.split(':').next().unwrap_or(hostport))
}

/// 只有明文 HTTP 门户支持按网卡绑定（HTTPS 仍走 ureq 默认路由）。
pub fn portal_can_bind(portal: &str) -> bool {
    portal.trim_start().starts_with("http://")
}

pub fn portal_is_loopback(portal: &str) -> bool {
    let Some(host) = portal_host(portal) else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host.starts_with("127.")
        || host == "::1"
        || host == "0.0.0.0"
}

/// 通过一次不发送数据的 UDP connect，让内核选默认出口源地址。
pub fn default_local_ip(portal: &str) -> Option<Ipv4Addr> {
    let host = portal_host(portal)?;
    let port = if portal.starts_with("https://") { 443 } else { 80 };
    let addr = (host, port).to_socket_addrs().ok()?.find_map(|a| match a {
        SocketAddr::V4(v4) => Some(v4),
        SocketAddr::V6(_) => None,
    })?;
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect(addr).ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(v4) => {
            let ip = *v4.ip();
            is_usable_v4(ip).then_some(ip)
        }
        SocketAddr::V6(_) => None,
    }
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "绑定网卡的请求仅支持 http:// 地址".to_string())?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if hostport.is_empty() {
        return Err(format!("URL 缺少主机名: {url}"));
    }
    let (host, port) = if let Some(after_bracket) = hostport.strip_prefix('[') {
        let end = after_bracket
            .find(']')
            .ok_or_else(|| format!("URL 主机格式错误: {url}"))?;
        let host = &after_bracket[..end];
        let tail = &after_bracket[end + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| format!("URL 端口错误: {url}"))?,
            None => 80,
        };
        (host.to_string(), port)
    } else if let Some((h, p)) = hostport.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| format!("URL 端口错误: {url}"))?;
        (h.to_string(), port)
    } else {
        (hostport.to_string(), 80)
    };
    Ok((host, port, path.to_string()))
}

#[cfg(target_os = "linux")]
fn bind_device(socket: &Socket, device: &str) -> Result<(), String> {
    match socket.bind_device(Some(device.as_bytes())) {
        Ok(()) => Ok(()),
        // 旧内核上 SO_BINDTODEVICE 需要 CAP_NET_RAW；普通用户退化为只绑定源 IP
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(()),
        Err(e) => Err(format!("绑定网卡 {device} 失败: {e}")),
    }
}

#[cfg(target_os = "macos")]
fn bind_device(socket: &Socket, device: &str) -> Result<(), String> {
    use std::ffi::CString;
    use std::num::NonZeroU32;

    let c = CString::new(device).map_err(|_| format!("非法网卡名: {device}"))?;
    // SAFETY: CString 保证以 NUL 结尾。
    let index = unsafe { libc::if_nametoindex(c.as_ptr()) };
    let Some(index) = NonZeroU32::new(index) else {
        return Err(format!("网卡 {device} 不存在"));
    };
    socket
        .bind_device_by_index_v4(Some(index))
        .map_err(|e| format!("绑定网卡 {device} 失败: {e}"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn bind_device(_socket: &Socket, _device: &str) -> Result<(), String> {
    // Windows 等平台暂不强制按设备绑定，退化为仅绑定源 IP（强主机模型通常够用）。
    Ok(())
}

fn decode_chunked(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(rel) = data[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("chunked 响应缺少块长度行".into());
        };
        let line_end = pos + rel;
        let line = String::from_utf8_lossy(&data[pos..line_end]);
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| format!("chunked 块长度非法: {size_text}"))?;
        pos = line_end + 2;
        if size == 0 {
            break;
        }
        if pos + size > data.len() {
            return Err("chunked 响应不完整".into());
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size;
        if data.get(pos..pos + 2) != Some(b"\r\n") {
            return Err("chunked 响应块缺少 CRLF".into());
        }
        pos += 2;
    }
    Ok(out)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, String> {
    let (head_end, sep_len) = if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        (i, 4)
    } else if let Some(i) = raw.windows(2).position(|w| w == b"\n\n") {
        (i, 2)
    } else {
        return Err("HTTP 响应缺少头部结束标记".into());
    };
    let head = String::from_utf8_lossy(&raw[..head_end]);
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("HTTP 状态行异常: {status_line}"))?;

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            content_length = value.parse::<usize>().ok();
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }

    let body_raw = &raw[head_end + sep_len..];
    let body_bytes = if chunked {
        decode_chunked(body_raw)?
    } else if let Some(len) = content_length {
        body_raw[..body_raw.len().min(len)].to_vec()
    } else {
        body_raw.to_vec()
    };
    Ok(HttpResponse {
        status,
        body: String::from_utf8_lossy(&body_bytes).into_owned(),
    })
}

/// 响应是否已收全（有 Content-Length 或 chunked 结束块时不再等连接关闭）
fn response_complete(raw: &[u8]) -> bool {
    let (head_end, sep_len) = if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        (i, 4)
    } else if let Some(i) = raw.windows(2).position(|w| w == b"\n\n") {
        (i, 2)
    } else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).to_ascii_lowercase();
    let body = &raw[head_end + sep_len..];
    if head.contains("transfer-encoding: chunked") {
        return body.ends_with(b"0\r\n\r\n");
    }
    for line in head.lines() {
        if let Some(v) = line.trim().strip_prefix("content-length:")
            && let Ok(len) = v.trim().parse::<usize>()
        {
            return body.len() >= len;
        }
    }
    false
}

/// 绑定指定网卡（可选）与本地 IP，发起一次 HTTP/1.1 GET。
///
/// `device` 为 `None` 时只绑定源 IP（用于本机回环/单元测试）；正常多网卡
/// 调用传入接口名。
pub fn http_get_bound(
    url: &str,
    iface: &Interface,
    device: Option<&str>,
    timeout: Duration,
    ua: &str,
    extra_headers: &[(&str, &str)],
) -> Result<HttpResponse, String> {
    let (host, port, path) = parse_http_url(url)?;
    let remote = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("解析 {host} 失败: {e}"))?
        .find_map(|a| match a {
            SocketAddr::V4(v4) => Some(v4),
            SocketAddr::V6(_) => None,
        })
        .ok_or_else(|| format!("{host} 没有 IPv4 地址"))?;

    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
        .map_err(|e| format!("创建 socket 失败: {e}"))?;
    if let Some(dev) = device {
        bind_device(&socket, dev)?;
    }
    let local: SocketAddr = SocketAddrV4::new(iface.ip, 0).into();
    socket
        .bind(&local.into())
        .map_err(|e| format!("绑定本地地址 {} 失败: {e}", iface.ip))?;
    socket
        .connect_timeout(&remote.into(), timeout)
        .map_err(|e| format!("连接 {host}:{port} 失败: {e}"))?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("设置读超时失败: {e}"))?;
    socket
        .set_write_timeout(Some(timeout))
        .map_err(|e| format!("设置写超时失败: {e}"))?;

    let mut stream: TcpStream = socket.into();
    let host_header = if port == 80 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: {ua}\r\nAccept: */*\r\nConnection: close\r\n"
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("发送请求失败: {e}"))?;

    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > 4 * 1024 * 1024 {
                    return Err("HTTP 响应超过 4MB".into());
                }
                if response_complete(&raw) {
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if raw.is_empty() {
                    return Err(format!("读取响应超时: {e}"));
                }
                break;
            }
            Err(e) => return Err(format!("读取响应失败: {e}")),
        }
    }
    parse_http_response(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn virtual_names_are_filtered() {
        for name in [
            "lo0", "lo", "utun3", "awdl0", "bridge0", "anpi0", "docker0", "veth1a", "br-lan",
            "tun0", "tailscale0",
        ] {
            assert!(is_virtual_name(name), "{name} 应被过滤");
        }
        for name in ["en0", "en1", "eth0", "wlan0", "wlp2s0", "enp3s0", "wwan0"] {
            assert!(!is_virtual_name(name), "{name} 不应被过滤");
        }
    }

    #[test]
    fn detects_loopback_portal() {
        assert!(portal_is_loopback("http://127.0.0.1:18080"));
        assert!(portal_is_loopback("http://localhost:8080/x"));
        assert!(!portal_is_loopback("http://202.198.1.80"));
        assert_eq!(portal_host("http://202.198.1.80:8080/x"), Some("202.198.1.80"));
    }

    #[test]
    fn parses_url_variants() {
        assert_eq!(
            parse_http_url("http://10.1.2.3/a?b=1").unwrap(),
            ("10.1.2.3".into(), 80, "/a?b=1".into())
        );
        assert_eq!(
            parse_http_url("http://10.1.2.3:8080").unwrap(),
            ("10.1.2.3".into(), 8080, "/".into())
        );
        assert!(parse_http_url("https://x/").is_err());
    }

    #[test]
    fn parses_response_and_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloextra";
        let r = parse_http_response(raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, "hello");

        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
        let r = parse_http_response(raw).unwrap();
        assert_eq!(r.body, "hello");
    }

    #[test]
    fn bound_http_get_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.starts_with("GET /cgi-bin/x?a=1 HTTP/1.1\r\n"));
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
        });
        let iface = Interface {
            name: "lo0".into(),
            ip: Ipv4Addr::LOCALHOST,
        };
        let resp = http_get_bound(
            &format!("http://127.0.0.1:{port}/cgi-bin/x?a=1"),
            &iface,
            None,
            Duration::from_secs(2),
            "test-ua",
            &[],
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "ok");
        handle.join().unwrap();
    }
}
