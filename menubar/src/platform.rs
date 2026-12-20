//! 平台相关实现：主目录、打开文件、数值输入框、日志路径、凭据存取。
//!
//! 三端（macOS / Windows / Linux）各自走原生方式，其余平台降级为可用即可。

#![allow(unused_variables)]

use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------------------
// 主目录
// ---------------------------------------------------------------------------
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

// ---------------------------------------------------------------------------
// 用系统默认程序打开文本文件
// ---------------------------------------------------------------------------
pub fn open_text_file(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open").arg("-t").arg(path).status().map_err(|e| e.to_string())?;
        if !status.success() { return Err(format!("系统打开文件失败: {status}")); }
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("notepad").arg(path).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if Command::new("xdg-open").arg(path).spawn().is_err() {
            Command::new("gedit").arg(path).spawn().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 数值输入框（自定义检测间隔）
// ---------------------------------------------------------------------------
#[cfg(target_os = "macos")]
pub fn prompt_number(title: &str, prompt: &str, default: u64) -> Option<u64> {
    let script = format!(
        "text returned of (display dialog \"{prompt}\" default answer \"{default}\" \
         with title \"{title}\" buttons {{\"取消\", \"保存\"}} default button \"保存\")"
    );
    let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(target_os = "windows")]
pub fn prompt_number(title: &str, prompt: &str, default: u64) -> Option<u64> {
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         $v=[Microsoft.VisualBasic.Interaction]::InputBox('{prompt}','{title}','{default}'); \
         if($v){{Write-Output $v}}"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn prompt_number(title: &str, prompt: &str, default: u64) -> Option<u64> {
    let def = default.to_string();

    // zenity（GNOME）
    if let Ok(out) = Command::new("zenity")
        .args([
            "--entry",
            "--title",
            title,
            "--text",
            prompt,
            "--entry-text",
            &def,
        ])
        .output()
        && out.status.success()
        && let Ok(v) = String::from_utf8_lossy(&out.stdout).trim().parse()
    {
        return Some(v);
    }

    // kdialog（KDE）
    if let Ok(out) = Command::new("kdialog")
        .args(["--title", title, "--inputbox", prompt, &def])
        .output()
        && out.status.success()
        && let Ok(v) = String::from_utf8_lossy(&out.stdout).trim().parse()
    {
        return Some(v);
    }

    eprintln!("需要 zenity 或 kdialog 才能弹输入框；也可直接改配置文件或用 set-interval 命令");
    None
}

// ---------------------------------------------------------------------------
// 文本 / 密码输入框（网卡账号设置）
// ---------------------------------------------------------------------------
#[cfg(target_os = "macos")]
fn applescript_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\n', '\r'], " ")
}

/// 单行文本输入（设置某张网卡的账号）
#[cfg(target_os = "macos")]
pub fn prompt_text(title: &str, prompt: &str, default: &str) -> Option<String> {
    let script = format!(
        "text returned of (display dialog \"{}\" default answer \"{}\" with title \"{}\" buttons {{\"取消\", \"下一步\"}} default button \"下一步\")",
        applescript_escape(prompt),
        applescript_escape(default),
        applescript_escape(title)
    );
    let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string(),
    )
}

/// 密码输入（隐藏回显）
#[cfg(target_os = "macos")]
pub fn prompt_password(title: &str, prompt: &str) -> Option<String> {
    let script = format!(
        "text returned of (display dialog \"{}\" default answer \"\" with hidden answer with title \"{}\" buttons {{\"取消\", \"保存\"}} default button \"保存\")",
        applescript_escape(prompt),
        applescript_escape(title)
    );
    let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string(),
    )
}

#[cfg(target_os = "windows")]
fn powershell_escape(text: &str) -> String {
    text.replace('\'', "''").replace(['\n', '\r'], " ")
}

#[cfg(target_os = "windows")]
pub fn prompt_text(title: &str, prompt: &str, default: &str) -> Option<String> {
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         $v=[Microsoft.VisualBasic.Interaction]::InputBox('{}','{}','{}'); \
         if($v){{[Console]::Out.Write($v)}}",
        powershell_escape(prompt),
        powershell_escape(title),
        powershell_escape(default)
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    (!value.is_empty()).then_some(value)
}

#[cfg(target_os = "windows")]
pub fn prompt_password(title: &str, prompt: &str) -> Option<String> {
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         $v=[Microsoft.VisualBasic.Interaction]::InputBox('{}','{}',''); \
         if($v){{[Console]::Out.Write($v)}}",
        powershell_escape(prompt),
        powershell_escape(title)
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    (!value.is_empty()).then_some(value)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn prompt_text(title: &str, prompt: &str, default: &str) -> Option<String> {
    // zenity（GNOME）
    match Command::new("zenity")
        .args([
            "--entry",
            "--title",
            title,
            "--text",
            prompt,
            "--entry-text",
            default,
        ])
        .output()
    {
        Ok(out) => {
            if !out.status.success() {
                return None;
            }
            return Some(
                String::from_utf8_lossy(&out.stdout)
                    .trim_end_matches(['\r', '\n'])
                    .to_string(),
            );
        }
        Err(_) => {}
    }
    // kdialog（KDE）
    match Command::new("kdialog")
        .args(["--title", title, "--inputbox", prompt, default])
        .output()
    {
        Ok(out) if out.status.success() => Some(
            String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string(),
        ),
        Ok(_) => None,
        Err(_) => {
            eprintln!("需要 zenity 或 kdialog 才能弹输入框；也可直接改 config.json");
            None
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn prompt_password(title: &str, prompt: &str) -> Option<String> {
    match Command::new("zenity")
        .args([
            "--entry",
            "--hide-text",
            "--title",
            title,
            "--text",
            prompt,
        ])
        .output()
    {
        Ok(out) => {
            if !out.status.success() {
                return None;
            }
            return Some(
                String::from_utf8_lossy(&out.stdout)
                    .trim_end_matches(['\r', '\n'])
                    .to_string(),
            );
        }
        Err(_) => {}
    }
    match Command::new("kdialog")
        .args(["--title", title, "--password", prompt])
        .output()
    {
        Ok(out) if out.status.success() => Some(
            String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string(),
        ),
        Ok(_) => None,
        Err(_) => {
            eprintln!("需要 zenity 或 kdialog 才能弹密码框；也可直接改 config.json");
            None
        }
    }
}

// ---------------------------------------------------------------------------
// 日志路径
// ---------------------------------------------------------------------------
pub fn log_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(h) = home_dir() {
            return h.join("Library/Logs/jlau-srun.log");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(d).join("JLAUSrun/logs/jlau-srun.log");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(h) = home_dir() {
            return h.join(".local/state/jlau-srun/jlau-srun.log");
        }
    }
    PathBuf::from("jlau-srun.log")
}

// ---------------------------------------------------------------------------
// 打开链接、提示更新结果
// ---------------------------------------------------------------------------
pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open").arg(url).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("打开链接失败: {status}"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .map_err(|e| format!("打开链接失败: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("打开链接失败: {e}"))?;
    }
    Ok(())
}

pub fn alert(title: &str, message: &str) {
    let _ = dialog(title, message, false);
}

/// 用户选择确认时返回 true。没有图形对话框时返回 false。
pub fn confirm(title: &str, message: &str) -> bool {
    dialog(title, message, true).unwrap_or(false)
}

fn dialog(title: &str, message: &str, ask: bool) -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        return macos_dialog(title, message, ask);
    }
    #[cfg(target_os = "windows")]
    {
        return windows_dialog(title, message, ask);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return linux_dialog(title, message, ask);
    }
    #[allow(unreachable_code)]
    {
        let _ = (title, message, ask);
        None
    }
}

#[cfg(target_os = "macos")]
fn macos_dialog(title: &str, message: &str, ask: bool) -> Option<bool> {
    let title = apple_escape(title);
    let message = apple_escape(message);
    let buttons = if ask {
        "buttons {\"稍后\", \"安装更新\"} default button \"安装更新\""
    } else {
        "buttons {\"好\"} default button \"好\""
    };
    let script = format!("button returned of (display dialog \"{message}\" with title \"{title}\" {buttons})");
    let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
    if !out.status.success() {
        return Some(false);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(!ask || text.contains("安装更新"))
}

#[cfg(target_os = "macos")]
fn apple_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "windows")]
fn windows_dialog(title: &str, message: &str, ask: bool) -> Option<bool> {
    let title = title.replace('\'', "''");
    let message = message.replace('\'', "''");
    let buttons = if ask { "YesNo" } else { "OK" };
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $r=[System.Windows.Forms.MessageBox]::Show('{message}','{title}','{buttons}','Information'); \
         if($r -eq 'Yes'){{'yes'}}else{{'no'}}"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(!ask || String::from_utf8_lossy(&out.stdout).contains("yes"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_dialog(title: &str, message: &str, ask: bool) -> Option<bool> {
    let kind = if ask { "--question" } else { "--info" };
    if let Ok(status) = Command::new("zenity")
        .args([kind, "--title", title, "--text", message])
        .status()
    {
        return Some(!ask || status.success());
    }
    let kind = if ask { "--yesno" } else { "--msgbox" };
    if let Ok(status) = Command::new("kdialog").args(["--title", title, kind, message]).status() {
        return Some(!ask || status.success());
    }
    None
}

/// 追加不含账号、密码或认证参数的运行状态。
pub fn log_status(message: &str) -> std::io::Result<()> {
    use std::io::Write;

    let path = log_path();
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    writeln!(file, "[{timestamp}] {message}")
}

// ---------------------------------------------------------------------------
// GTK（Linux 托盘 / 菜单后端）
// ---------------------------------------------------------------------------
// muda 与 tray-icon 在 Linux 上建菜单走 gtk-rs，`assert_initialized_main_thread!`
// 检查的是 gtk-rs 自己的 INITIALIZED 原子量和主线程 thread-local，只有 Rust 侧的
// `gtk::init()` 会设置它们。winit 0.30 的 X11 后端不调用它，LD_PRELOAD 里调 C 的
// gtk_init() 也绕不过去，因此这里在创建任何菜单之前显式初始化一次。

#[cfg(target_os = "linux")]
static GTK_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 初始化 GTK。必须在主线程、创建菜单/托盘之前调用；重复调用直接返回 Ok。
pub fn init_gui() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        let mut result = Ok(());
        ONCE.call_once(|| match gtk::init() {
            Ok(()) => GTK_READY.store(true, std::sync::atomic::Ordering::Release),
            Err(e) => result = Err(format!("GTK 初始化失败: {e}")),
        });
        result
    }
    #[cfg(not(target_os = "linux"))]
    Ok(())
}

/// 派发一遍 GTK 主上下文里已排队的事件。
///
/// Linux 上没有单独的 GTK 主循环线程：libappindicator 通过 DBus 注册托盘项、
/// 菜单项的 activate 信号，全靠默认 GMainContext 被迭代才会走到，
/// 所以由 winit 的 `about_to_wait` 定时调用这里，否则托盘图标不出现、菜单点了没反应。
pub fn pump_gui() {
    #[cfg(target_os = "linux")]
    {
        if !GTK_READY.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
}

// ---------------------------------------------------------------------------
// 凭据（"keychain:服务名" 语法）
// ---------------------------------------------------------------------------
#[cfg(target_os = "macos")]
pub fn credential_read(service: &str, account: &str) -> Option<String> {
    let mut cmd = Command::new("security");
    cmd.args(["find-generic-password", "-s", service, "-w"]);
    if !account.is_empty() {
        cmd.args(["-a", account]);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let pwd = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if pwd.is_empty() { None } else { Some(pwd) }
}

#[cfg(target_os = "macos")]
pub fn credential_save(service: &str, account: &str, password: &str) -> Result<(), String> {
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", service, "-a", account])
        .output();
    let out = Command::new("security")
        .args([
            "add-generic-password",
            "-s",
            service,
            "-a",
            account,
            "-w",
            password,
            "-U",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(target_os = "linux")]
pub fn credential_read(service: &str, account: &str) -> Option<String> {
    // libsecret / GNOME Keyring
    let out = Command::new("secret-tool")
        .args(["lookup", "service", service, "account", account])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let pwd = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if pwd.is_empty() { None } else { Some(pwd) }
}

#[cfg(target_os = "linux")]
pub fn credential_save(service: &str, account: &str, password: &str) -> Result<(), String> {
    use std::io::Write;
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            "--label",
            service,
            "service",
            service,
            "account",
            account,
        ])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("secret-tool 不可用: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(password.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("secret-tool 返回失败".into())
    }
}

#[cfg(target_os = "windows")]
pub fn credential_read(service: &str, account: &str) -> Option<String> {
    // Windows 凭据管理器：cmdkey 只能存不能读，这里不做支持
    let _ = (service, account);
    None
}

#[cfg(target_os = "windows")]
pub fn credential_save(service: &str, account: &str, password: &str) -> Result<(), String> {
    let _ = (service, account, password);
    Err("Windows 端暂不支持写入系统凭据，请把密码写进 config.json 或用环境变量 SRUN_PASS".into())
}

// ---------------------------------------------------------------------------
// macOS 顶部横向网卡选择条
// ---------------------------------------------------------------------------
/// 把菜单第 0 项替换成横向的 NSSegmentedControl；点击切换后回调索引。
/// 非 macOS 平台为空实现（用「网卡」子菜单选择）。
#[cfg(target_os = "macos")]
pub fn install_interface_selector(
    menu: &muda::Menu,
    labels: &[String],
    selected: usize,
    on_select: impl Fn(usize) + 'static,
) {
    interface_selector::install(menu, labels, selected, on_select);
}

#[cfg(not(target_os = "macos"))]
pub fn install_interface_selector(
    _menu: &muda::Menu,
    _labels: &[String],
    _selected: usize,
    _on_select: impl Fn(usize) + 'static,
) {
}

#[cfg(target_os = "macos")]
mod interface_selector {
    use std::cell::RefCell;

    use muda::ContextMenu;
    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{DeclaredClass, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSSegmentSwitchTracking, NSSegmentedControl};
    use objc2_foundation::{MainThreadMarker, NSPoint, NSString};

    type SelectCallback = Box<dyn Fn(usize)>;

    struct SelectorIvars {
        callback: RefCell<Option<SelectCallback>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = SelectorIvars]
        struct SelectorTarget;

        impl SelectorTarget {
            #[unsafe(method(segmentChanged:))]
            fn segment_changed(&self, sender: Option<&NSSegmentedControl>) {
                let Some(sender) = sender else { return };
                let index = sender.selectedSegment();
                if index < 0 {
                    return;
                }
                if let Some(item) = sender.enclosingMenuItem()
                    && let Some(menu) = unsafe { item.menu() }
                {
                    menu.cancelTracking();
                }
                if let Some(callback) = self.ivars().callback.borrow().as_ref() {
                    callback(index as usize);
                }
            }
        }
    );

    thread_local! {
        static ACTIVE_TARGET: RefCell<Option<Retained<SelectorTarget>>> = const { RefCell::new(None) };
    }

    pub(super) fn install(
        menu: &muda::Menu,
        labels: &[String],
        selected: usize,
        on_select: impl Fn(usize) + 'static,
    ) {
        if labels.is_empty() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        let width = (labels.len() as f64 * 96.0).max(248.0);
        let height = 30.0;
        let frame = objc2_foundation::NSRect::new(
            NSPoint::new(0.0, 0.0),
            objc2_foundation::NSSize::new(width, height),
        );
        let control = NSSegmentedControl::initWithFrame(NSSegmentedControl::alloc(mtm), frame);
        control.setSegmentCount(labels.len() as isize);
        control.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
        for (idx, label) in labels.iter().enumerate() {
            control.setLabel_forSegment(&NSString::from_str(label), idx as isize);
        }
        let picked = selected.min(labels.len() - 1);
        control.setSelectedSegment(picked as isize);

        let allocated = SelectorTarget::alloc(mtm).set_ivars(SelectorIvars {
            callback: RefCell::new(Some(Box::new(on_select))),
        });
        let target: Retained<SelectorTarget> = unsafe { msg_send![super(allocated), init] };
        unsafe {
            control.setTarget(Some(&target));
            control.setAction(Some(objc2::sel!(segmentChanged:)));
        }

        let ns_menu_ptr = menu.ns_menu();
        if ns_menu_ptr.is_null() {
            return;
        }
        // SAFETY: muda 返回的 NSMenu 指针在 menu 生命周期内有效。
        let ns_menu: &objc2_app_kit::NSMenu = unsafe { &*ns_menu_ptr.cast() };
        let Some(item) = ns_menu.itemAtIndex(0) else {
            return;
        };
        item.setView(Some(&control));

        ACTIVE_TARGET.with(|slot| {
            *slot.borrow_mut() = Some(target);
        });
    }
}
