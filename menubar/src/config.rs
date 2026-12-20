//! 配置读取 / 钥匙串密码

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform;

fn default_portal() -> String {
    "http://202.198.1.80".into()
}
fn default_ac_id() -> String {
    "4".into()
}
fn default_interval() -> u64 {
    30
}
fn default_true() -> bool {
    true
}

/// 单张网卡的账号覆盖配置。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct InterfaceAccount {
    /// 账号；留空则回退到全局账号
    #[serde(default)]
    pub user: String,
    /// 明文密码，或 "keychain:服务名"
    #[serde(default)]
    pub password: String,
    /// "auto"（默认，自动登录）或 "free"（免费区域，免登录）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
}

impl InterfaceAccount {
    pub fn is_free(&self) -> bool {
        self.mode.eq_ignore_ascii_case("free")
    }
}

/// 某张网卡实际生效的账号（已合并全局回退与免登录模式）。
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveAccount {
    pub user: String,
    pub password: Option<String>,
    /// 免费区域：只探测连通性，不发起认证
    pub free: bool,
    /// 命中的 interface_accounts key
    pub source_key: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Config {
    #[serde(default = "default_portal")]
    pub portal: String,
    #[serde(default = "default_ac_id")]
    pub ac_id: String,
    #[serde(default)]
    pub user: String,
    /// 明文密码，或 "keychain:服务名"
    #[serde(default)]
    pub password: String,
    /// 按网卡单独配置账号：key 为网卡名（如 en0 / wlx...）或 IPv4
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub interface_accounts: BTreeMap<String, InterfaceAccount>,
    /// 断网检测间隔（秒）
    #[serde(default = "default_interval")]
    pub interval: u64,
    /// "hmac"（默认）或 "concat"
    #[serde(default)]
    pub hmd5_mode: String,
    /// 自助服务平台地址；留空则由 `portal` 推导（同主机 :8800）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub selfservice: String,
    #[serde(default = "default_true")]
    pub auto_login: bool,
}

impl Default for Config {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

impl Config {
    pub fn compat_md5(&self) -> bool {
        self.hmd5_mode.eq_ignore_ascii_case("concat")
    }

    /// 自助服务平台（`/site/sso`、`/home`）的根地址。
    pub fn self_service_base(&self) -> String {
        let custom = self.selfservice.trim().trim_end_matches('/');
        if custom.is_empty() {
            crate::selfservice::base_url(&self.portal)
        } else {
            custom.to_string()
        }
    }

    /// 依次尝试若干候选路径
    pub fn locate() -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(p) = std::env::var("JLAU_CONFIG") {
            candidates.push(PathBuf::from(p));
        }
        if let Some(home) = platform::home_dir() {
            candidates.push(home.join("Library/Application Support/JLAUSrun/config.json"));
            candidates.push(home.join(".config/jlau-srun/config.json"));
            candidates.push(home.join(".config/JLAUSrun/config.json"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("JLAUSrun/config.json"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("config.json"));
            candidates.push(cwd.join("../config.json"));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join("config.json"));
            candidates.push(dir.join("../../../config.json"));
        }
        candidates.into_iter().find(|p| p.exists())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败: {e}", path.display()))
    }

    /// 写回配置文件（保留其余字段，2 空格缩进）
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| format!("序列化失败: {e}"))?;
        std::fs::write(path, format!("{text}\n")).map_err(|e| format!("写入失败: {e}"))
    }

    /// 没有配置文件时，返回默认落盘位置
    pub fn default_path() -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            if let Some(h) = platform::home_dir() {
                return h.join("Library/Application Support/JLAUSrun/config.json");
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(d) = std::env::var_os("APPDATA") {
                return PathBuf::from(d).join("JLAUSrun/config.json");
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if let Some(h) = platform::home_dir() {
                return h.join(".config/jlau-srun/config.json");
            }
        }
        PathBuf::from("config.json")
    }

    pub fn load_or_default() -> (Self, Option<PathBuf>) {
        match Self::locate() {
            Some(p) => match Self::load(&p) {
                Ok(cfg) => (cfg, Some(p)),
                Err(e) => {
                    eprintln!("[config] {e}");
                    (Self::default(), Some(p))
                }
            },
            None => (Self::default(), None),
        }
    }

    /// 解析密码：支持 "keychain:服务名"
    pub fn resolve_password(&self) -> Option<String> {
        Self::resolve_password_for(&self.user, &self.password)
    }

    fn resolve_password_for(user: &str, password: &str) -> Option<String> {
        if password.is_empty() {
            return None;
        }
        if let Some(svc) = password.strip_prefix("keychain:") {
            return keychain_read(svc, user);
        }
        Some(password.to_string())
    }

    fn find_override(&self, name: Option<&str>, ip: Option<&str>) -> Option<(String, &InterfaceAccount)> {
        if let Some(name) = name.map(str::trim).filter(|s| !s.is_empty())
            && let Some(entry) = self.interface_accounts.get(name)
        {
            return Some((name.to_string(), entry));
        }
        if let Some(ip) = ip.map(str::trim).filter(|s| !s.is_empty())
            && let Some(entry) = self.interface_accounts.get(ip)
        {
            return Some((ip.to_string(), entry));
        }
        None
    }

    /// 状态栏展示用：不解析密码，只返回账号名或「免费区域」。
    pub fn account_user_label(&self, name: Option<&str>, ip: Option<&str>) -> String {
        if let Some((_, entry)) = self.find_override(name, ip) {
            if entry.is_free() {
                return "免费区域".into();
            }
            let user = entry.user.trim();
            if !user.is_empty() {
                return user.to_string();
            }
        }
        let global = self.user.trim();
        if global.is_empty() {
            "未配置".into()
        } else {
            global.to_string()
        }
    }

    /// 取某张网卡实际使用的账号：先按网卡名、再按 IP 匹配 `interface_accounts`，
    /// 未命中或账号留空时回退全局账号；`mode=free` 时标记为免登录。
    pub fn account_for(&self, name: Option<&str>, ip: Option<&str>) -> EffectiveAccount {
        if let Some((key, entry)) = self.find_override(name, ip) {
            if entry.is_free() {
                let user = if entry.user.trim().is_empty() {
                    self.user.trim().to_string()
                } else {
                    entry.user.trim().to_string()
                };
                return EffectiveAccount {
                    user,
                    password: None,
                    free: true,
                    source_key: Some(key),
                };
            }
            let user = entry.user.trim();
            if !user.is_empty() {
                return EffectiveAccount {
                    user: user.to_string(),
                    password: Self::resolve_password_for(user, &entry.password),
                    free: false,
                    source_key: Some(key),
                };
            }
        }

        let user = self.user.trim().to_string();
        let password = if user.is_empty() {
            None
        } else {
            Self::resolve_password_for(&user, &self.password)
        };
        EffectiveAccount {
            user,
            password,
            free: false,
            source_key: None,
        }
    }
}

/// 读系统凭据（macOS 钥匙串 / Linux secret-tool）
pub fn keychain_read(service: &str, account: &str) -> Option<String> {
    platform::credential_read(service, account)
}

/// 写系统凭据
pub fn keychain_save(service: &str, account: &str, password: &str) -> Result<(), String> {
    platform::credential_save(service, account, password)
}
