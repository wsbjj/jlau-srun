//! 对照 GitHub Release 检查是否有更新。

use std::cmp::Ordering;
use std::time::Duration;

const REPO: &str = "wsbjj/jlau-srun";
const USER_AGENT: &str = concat!("jlau-srun/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub summary: String,
    pub latest: Option<String>,
    pub page: Option<String>,
    /// 当前平台安装包（.dmg / .exe / .tar.gz）的下载直链
    pub download_url: Option<String>,
    pub newer: bool,
}

/// 读取 macOS 系统代理（`scutil --proxy`），解析 HTTP/HTTPS 代理地址。
#[cfg(any(target_os = "macos", test))]
fn parse_scutil_proxy(text: &str) -> Option<String> {
    let mut https_enable = false;
    let mut http_enable = false;
    let mut https_host = String::new();
    let mut https_port = String::new();
    let mut http_host = String::new();
    let mut http_port = String::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(" : ") else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "HTTPSEnable" => https_enable = value == "1",
            "HTTPSProxy" => https_host = value.to_string(),
            "HTTPSPort" => https_port = value.to_string(),
            "HTTPEnable" => http_enable = value == "1",
            "HTTPProxy" => http_host = value.to_string(),
            "HTTPPort" => http_port = value.to_string(),
            _ => {}
        }
    }
    if https_enable && !https_host.is_empty() && !https_port.is_empty() {
        return Some(format!("http://{https_host}:{https_port}"));
    }
    if http_enable && !http_host.is_empty() && !http_port.is_empty() {
        return Some(format!("http://{http_host}:{http_port}"));
    }
    None
}

#[cfg(target_os = "macos")]
fn system_proxy_url() -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_scutil_proxy(&String::from_utf8_lossy(&out.stdout))
}

/// 更新请求走系统代理：先看环境变量（`HTTPS_PROXY` 等），macOS 再看系统网络设置。
/// 很多机器直连 GitHub Release 资产会卡死，必须走本机代理才能下载。
fn detect_proxy() -> Option<ureq::Proxy> {
    if let Some(proxy) = ureq::Proxy::try_from_env() {
        return Some(proxy);
    }
    #[cfg(target_os = "macos")]
    if let Some(url) = system_proxy_url()
        && let Ok(proxy) = ureq::Proxy::new(&url)
    {
        return Some(proxy);
    }
    None
}

fn http_agent(timeout: Duration) -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(20)));
    if let Some(proxy) = detect_proxy() {
        builder = builder.proxy(Some(proxy));
    }
    builder.build().into()
}

pub fn check(current: &str) -> UpdateReport {
    match fetch_latest() {
        Ok(release) => {
            let newer = compare_versions(current, &release.version) == Ordering::Less;
            let summary = if newer {
                format!("发现新版本 {}，当前版本 {current}", release.version)
            } else {
                format!("已是最新版本 {current}")
            };
            UpdateReport {
                summary,
                latest: Some(release.version),
                page: Some(release.page),
                download_url: release.download_url,
                newer,
            }
        }
        Err(err) => UpdateReport {
            summary: format!("检查更新失败: {err}"),
            latest: None,
            page: None,
            download_url: None,
            newer: false,
        },
    }
}

struct Release {
    version: String,
    page: String,
    download_url: Option<String>,
}

const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(target_os = "windows") {
    "windows"
} else {
    "linux"
};

/// 按 Release 资产名匹配当前平台安装包
fn asset_matches(name: &str, platform: &str) -> bool {
    match platform {
        "macos" => name.ends_with(".dmg"),
        "windows" => name.ends_with(".exe"),
        "linux" => name.ends_with(".tar.gz") || name.ends_with(".tgz"),
        _ => false,
    }
}

fn fetch_latest() -> Result<Release, String> {
    let agent = http_agent(Duration::from_secs(12));
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut response = agent
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|err| format!("请求失败: {err}"))?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|err| format!("读取响应失败: {err}"))?;
    let value: serde_json::Value = serde_json::from_str(&body).map_err(|err| format!("解析失败: {err}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|item| item.as_str())
        .ok_or("响应缺少版本号")?;
    let page = value
        .get("html_url")
        .and_then(|item| item.as_str())
        .unwrap_or("https://github.com/wsbjj/jlau-srun/releases/latest")
        .to_string();
    let download_url = value
        .get("assets")
        .and_then(|item| item.as_array())
        .and_then(|assets| {
            assets.iter().find_map(|asset| {
                let name = asset.get("name").and_then(|item| item.as_str())?;
                if !asset_matches(name, PLATFORM) {
                    return None;
                }
                asset
                    .get("browser_download_url")
                    .and_then(|item| item.as_str())
                    .map(str::to_string)
            })
        });
    Ok(Release {
        version: tag.trim().trim_start_matches('v').to_string(),
        page,
        download_url,
    })
}

/// macOS：下载 DMG、挂载，并启动脱离当前进程的替换脚本。
///
/// 脚本会等待旧进程退出，再把新 `.app` 换到原位置、清掉隔离属性并重新打开，
/// 因此不再需要手动退出旧版本，也不会因浏览器下载带来 Gatekeeper 提示。
#[cfg(target_os = "macos")]
pub fn install_macos_update(url: &str, version: &str) -> Result<String, String> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    let tmp = std::env::temp_dir().join(format!("jlau-srun-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败: {e}"))?;

    let dmg = tmp.join("update.dmg");
    if let Err(e) = download_file(url, &dmg) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }

    let mount = tmp.join("mnt");
    if let Err(e) = fs::create_dir_all(&mount) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("创建挂载点失败: {e}"));
    }
    let attached = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg)
        .status();
    if !matches!(attached, Ok(status) if status.success()) {
        let _ = Command::new("/usr/bin/hdiutil").arg("detach").arg(&mount).arg("-quiet").status();
        let _ = fs::remove_dir_all(&tmp);
        return Err("挂载更新镜像（DMG）失败".into());
    }

    let prepared: Result<(PathBuf, PathBuf), String> = (|| {
        let mut new_app = None;
        for entry in fs::read_dir(&mount).map_err(|e| format!("读取更新镜像失败: {e}"))? {
            let entry = entry.map_err(|e| format!("读取更新镜像失败: {e}"))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("app") && path.is_dir() {
                new_app = Some(path);
                break;
            }
        }
        let new_app = new_app.ok_or("更新镜像里没有 .app")?;
        let exe = std::env::current_exe().map_err(|e| format!("定位当前程序失败: {e}"))?;
        let dest = install_destination(&exe)?;
        let parent = dest.parent().ok_or("无法确定应用安装目录")?;
        let probe = parent.join(format!(".jlau-update-probe-{}", std::process::id()));
        fs::write(&probe, b"")
            .map_err(|e| format!("没有写入 {} 的权限（请先把应用放进 /Applications）: {e}", parent.display()))?;
        let _ = fs::remove_file(&probe);
        Ok((new_app, dest))
    })();
    let (new_app, dest) = match prepared {
        Ok(value) => value,
        Err(e) => {
            detach(&mount);
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };

    let script = std::env::temp_dir().join(format!("jlau-srun-update-{}.sh", std::process::id()));
    let script_body = r#"#!/bin/sh
pid="$1"
src="$2"
dest="$3"
mnt="$4"
tmp="$5"
stage="${dest}.jlau-new"
old="${dest}.jlau-old"

fail() {
  /usr/bin/osascript -e 'display alert "JLAU 校园网更新失败" message "请到 GitHub Releases 页面手动下载最新版本。"' >/dev/null 2>&1 || true
  /usr/bin/hdiutil detach "$mnt" -quiet >/dev/null 2>&1 || true
  rm -rf "$tmp"
  rm -f "$0"
  exit 1
}

i=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$i" -ge 150 ]; then break; fi
  sleep 0.2
  i=$((i + 1))
done
if kill -0 "$pid" 2>/dev/null; then
  kill "$pid" 2>/dev/null || true
  sleep 1
fi

rm -rf "$stage" "$old" || fail
/usr/bin/ditto "$src" "$stage" || fail
/usr/bin/xattr -dr com.apple.quarantine "$stage" >/dev/null 2>&1 || true

if [ -e "$dest" ]; then
  mv "$dest" "$old" || fail
  if ! mv "$stage" "$dest"; then
    mv "$old" "$dest" 2>/dev/null || true
    fail
  fi
  rm -rf "$old"
else
  mv "$stage" "$dest" || fail
fi

/usr/bin/hdiutil detach "$mnt" -quiet >/dev/null 2>&1 || true
rm -rf "$tmp"
rm -f "$0"
/usr/bin/open "$dest"
"#;
    if let Err(e) = fs::write(&script, script_body)
        .and_then(|_| fs::set_permissions(&script, fs::Permissions::from_mode(0o700)))
    {
        detach(&mount);
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("写入更新脚本失败: {e}"));
    }

    let spawned = Command::new("/bin/sh")
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(&new_app)
        .arg(&dest)
        .arg(&mount)
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    match spawned {
        Ok(_) => Ok(format!("已下载 v{version}，正在退出并完成安装…")),
        Err(e) => {
            detach(&mount);
            let _ = fs::remove_dir_all(&tmp);
            Err(format!("启动更新脚本失败: {e}"))
        }
    }
}

#[cfg(target_os = "macos")]
fn detach(mount: &std::path::Path) {
    let _ = std::process::Command::new("/usr/bin/hdiutil")
        .arg("detach")
        .arg(mount)
        .arg("-quiet")
        .status();
}

/// 自动更新要替换的 `.app` 路径；被 App Translocation 时落到 /Applications 同名应用。
#[cfg(target_os = "macos")]
fn install_destination(exe: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::path::PathBuf;

    let app = exe
        .ancestors()
        .find(|path| path.extension().and_then(|e| e.to_str()) == Some("app"))
        .ok_or("当前不是从 .app 运行，无法自动替换")?;
    if app.to_string_lossy().contains("AppTranslocation") {
        let name = app.file_name().ok_or("无法确定应用名称")?;
        return Ok(PathBuf::from("/Applications").join(name));
    }
    Ok(app.to_path_buf())
}

#[cfg(target_os = "macos")]
fn download_file(url: &str, dest: &std::path::Path) -> Result<(), String> {
    use std::fs::File;
    use std::io::copy;

    let agent = http_agent(Duration::from_secs(180));
    let mut response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|e| format!("下载更新失败: {e}"))?;
    let mut file = File::create(dest).map_err(|e| format!("创建更新文件失败: {e}"))?;
    copy(&mut response.body_mut().as_reader(), &mut file)
        .map_err(|e| format!("写入更新文件失败: {e}"))?;
    Ok(())
}

pub fn compare_versions(current: &str, latest: &str) -> Ordering {
    let current = version_parts(current);
    let latest = version_parts(latest);
    let len = current.len().max(latest.len());
    for index in 0..len {
        let left = current.get(index).copied().unwrap_or(0);
        let right = latest.get(index).copied().unwrap_or(0);
        match left.cmp(&right) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

fn version_parts(raw: &str) -> Vec<u64> {
    raw.trim()
        .trim_start_matches('v')
        .split('.')
        .map(|part| {
            part.chars()
                .take_while(|ch| ch.is_ascii_digit())
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::compare_versions;

    #[test]
    fn newer_patch_is_greater() {
        assert_eq!(compare_versions("1.0.1", "1.0.2"), Ordering::Less);
    }

    #[test]
    fn same_version_ignores_v_prefix() {
        assert_eq!(compare_versions("1.0.1", "v1.0.1"), Ordering::Equal);
    }

    #[test]
    fn older_release_is_not_an_update() {
        assert_eq!(compare_versions("1.0.1", "1.0.0"), Ordering::Greater);
    }

    #[test]
    fn missing_component_counts_as_zero() {
        assert_eq!(compare_versions("1.0", "1.0.1"), Ordering::Less);
    }

    #[test]
    fn parses_macos_system_proxy() {
        let text = r#"<dictionary> {
  ExceptionsList : <array> {
    0 : 127.0.0.1
    1 : localhost
  }
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7890
  HTTPSProxy : 127.0.0.1
  SOCKSEnable : 1
  SOCKSPort : 7890
  SOCKSProxy : 127.0.0.1
}"#;
        assert_eq!(
            super::parse_scutil_proxy(text).as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(super::parse_scutil_proxy("<dictionary> { HTTPEnable : 0 }"), None);
        let only_http = "<dictionary> {\n HTTPEnable : 1\n HTTPProxy : 10.0.0.2\n HTTPPort : 8080\n}";
        assert_eq!(
            super::parse_scutil_proxy(only_http).as_deref(),
            Some("http://10.0.0.2:8080")
        );
    }

    #[test]
    fn release_asset_names_match_platforms() {
        assert!(super::asset_matches("JLAU.-1.0.7.dmg", "macos"));
        assert!(super::asset_matches("JLAU-1.0.7-windows-x64.exe", "windows"));
        assert!(super::asset_matches("JLAU-1.0.7-linux-x64.tar.gz", "linux"));
        assert!(!super::asset_matches("config.example.json", "macos"));
        assert!(!super::asset_matches("JLAU-1.0.7.dmg", "windows"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn translocation_installs_into_applications() {
        let path = std::path::Path::new(
            "/private/var/folders/x/AppTranslocation/ABC/d/JLAU校园网.app/Contents/MacOS/jlau-srun-menubar",
        );
        let dest = super::install_destination(path).unwrap();
        assert_eq!(dest, std::path::PathBuf::from("/Applications/JLAU校园网.app"));
        let normal = std::path::Path::new("/Applications/JLAU校园网.app/Contents/MacOS/jlau-srun-menubar");
        assert_eq!(super::install_destination(normal).unwrap(), std::path::PathBuf::from("/Applications/JLAU校园网.app"));
    }
}
