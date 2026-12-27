//! 内置远程桌面主机的启停管理。
//!
//! 主机是随包分发的 TailRemote 2.5.1 官方 Windows 二进制（未修改、独立进程，
//! 许可证见 `tailremote/LICENSE`）。BinTier 负责启动、停止和展示连接信息，用户
//! 界面不出现第三方名称，也不需要用户自己启动外部程序。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};

use bin_ipc::IpcError;

pub(crate) const DIRECT_PORT: u16 = 7444;
const HOST_DIR: &str = "tailremote";
const HOST_EXE: &str = "TailRemote.exe";
const FIREWALL_RULE_NAME: &str = "BinTier 远程桌面";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 提权辅助进程标记：只加防火墙规则然后退出，不启动界面。
pub const FIREWALL_HELPER_ARG: &str = "--bintier-remote-firewall";

#[derive(Default)]
pub struct RemoteHostState {
    /// 本次 BinTier 进程是否把主机置于「已开启」状态；退出时只停自己管理的。
    managed: AtomicBool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RemoteHostView {
    pub running: bool,
    pub managed: bool,
    pub address: Option<String>,
    pub code: Option<String>,
    pub link: Option<String>,
    pub warning: Option<String>,
}

impl RemoteHostView {
    fn stopped() -> Self {
        Self {
            running: false,
            managed: false,
            address: None,
            code: None,
            link: None,
            warning: None,
        }
    }
}

#[tauri::command]
pub async fn remote_host_status(app: AppHandle) -> Result<RemoteHostView, IpcError> {
    blocking(move || status_sync(&app)).await
}

#[tauri::command]
pub async fn remote_host_start(app: AppHandle) -> Result<RemoteHostView, IpcError> {
    blocking(move || start_sync(&app)).await
}

#[tauri::command]
pub async fn remote_host_stop(app: AppHandle) -> Result<RemoteHostView, IpcError> {
    blocking(move || stop_sync(&app)).await
}

/// BinTier 退出时停掉本次开启的主机，避免后台残留进程。
pub fn shutdown_managed(app: &AppHandle) {
    crate::remote_guard::hide_card(app);
    let Some(state) = app.try_state::<RemoteHostState>() else {
        return;
    };
    if !state.managed.swap(false, Ordering::Relaxed) {
        return;
    }
    let Ok(exe) = host_exe(app) else {
        return;
    };
    let _ = host_command(&exe).arg("stop").output();
}

/// 提权辅助入口。返回 `Some(exit_code)` 表示本次进程只是来加防火墙规则的。
pub fn run_elevated_helper() -> Option<i32> {
    if !std::env::args().any(|arg| arg == FIREWALL_HELPER_ARG) {
        return None;
    }
    let ok = bin_platform::is_elevated()
        && host_exe_next_to_current()
            .map(|exe| install_firewall_rule(&exe))
            .unwrap_or(false);
    Some(if ok { 0 } else { 2 })
}

async fn blocking<F>(task: F) -> Result<RemoteHostView, IpcError>
where
    F: FnOnce() -> Result<RemoteHostView, IpcError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| IpcError::internal(format!("远程桌面主机任务失败：{e}")))?
}

pub(crate) fn host_exe(app: &AppHandle) -> Result<PathBuf, IpcError> {
    if let Some(candidate) = host_exe_next_to_current() {
        return Ok(candidate);
    }
    if let Ok(resource_dir) = app.path().resource_dir() {
        let candidate = resource_dir.join(HOST_DIR).join(HOST_EXE);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(IpcError::internal(
        "远程桌面组件不可用，请重新安装 BinTier",
    ))
}

fn host_exe_next_to_current() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(HOST_DIR).join(HOST_EXE);
    candidate.is_file().then_some(candidate)
}

pub(crate) fn host_command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn decode(output: &Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.stderr.is_empty() {
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    text
}

fn status_sync(app: &AppHandle) -> Result<RemoteHostView, IpcError> {
    let exe = host_exe(app)?;
    let output = host_command(&exe)
        .arg("status")
        .output()
        .map_err(|e| IpcError::internal(format!("无法读取远程桌面主机状态：{e}")))?;
    let managed = app
        .try_state::<RemoteHostState>()
        .map(|state| state.managed.load(Ordering::Relaxed))
        .unwrap_or(false);
    let view = view_from_status(
        output.status.success(),
        &decode(&output),
        managed,
    );
    if view.running {
        crate::remote_guard::ensure_monitor(app);
    }
    Ok(view)
}

fn view_from_status(running: bool, text: &str, managed: bool) -> RemoteHostView {
    if !running {
        return RemoteHostView::stopped();
    }
    let link = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- "))
        .find(|rest| rest.starts_with("http://") || rest.starts_with("https://"))
        .map(|rest| rest.trim().to_string());
    let (address, code) = match link.as_deref() {
        Some(link) => split_link(link),
        None => (None, None),
    };
    RemoteHostView {
        running: true,
        managed,
        address,
        code,
        link,
        warning: None,
    }
}

fn split_link(link: &str) -> (Option<String>, Option<String>) {
    let Ok(url) = tauri::Url::parse(link) else {
        return (None, None);
    };
    let code = url
        .path()
        .trim_matches('/')
        .strip_prefix("t/")
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            url.query_pairs()
                .find(|(key, _)| key == "token")
                .map(|(_, value)| value.into_owned())
        });
    let mut base = url;
    base.set_path("/");
    base.set_query(None);
    base.set_fragment(None);
    let address = base.as_str().trim_end_matches('/').to_string();
    (Some(address), code)
}

fn start_sync(app: &AppHandle) -> Result<RemoteHostView, IpcError> {
    let exe = host_exe(app)?;
    ensure_firewall_before_start(&exe)?;
    suppress_autostart();

    let output = host_command(&exe)
        .args(["start", "--headless"])
        .output()
        .map_err(|e| IpcError::internal(format!("无法启动远程桌面主机：{e}")))?;
    if !output.status.success() {
        return Err(IpcError::internal(format!(
            "启动远程桌面主机失败（退出码 {}）",
            output.status.code().unwrap_or(-1)
        )));
    }

    if let Some(state) = app.try_state::<RemoteHostState>() {
        state.managed.store(true, Ordering::Relaxed);
    }

    let mut view = status_sync(app)?;
    if view.link.is_none() {
        let direct = host_command(&exe)
            .args(["direct", "on", "--port", &DIRECT_PORT.to_string()])
            .output()
            .map_err(|e| IpcError::internal(format!("无法开启局域网监听：{e}")))?;
        if !direct.status.success() {
            return Err(IpcError::internal(format!(
                "无法开启远程桌面局域网监听（退出码 {}）",
                direct.status.code().unwrap_or(-1)
            )));
        }
        view = status_sync(app)?;
    }
    if view.link.is_none() {
        view.warning = Some("远程桌面已启动，但还没有获取到局域网连接地址。".into());
    }
    Ok(view)
}

fn stop_sync(app: &AppHandle) -> Result<RemoteHostView, IpcError> {
    let exe = host_exe(app)?;
    let output = host_command(&exe)
        .arg("stop")
        .output()
        .map_err(|e| IpcError::internal(format!("无法停止远程桌面主机：{e}")))?;
    if let Some(state) = app.try_state::<RemoteHostState>() {
        state.managed.store(false, Ordering::Relaxed);
    }
    if !output.status.success() {
        return Err(IpcError::internal(format!(
            "停止远程桌面主机失败（退出码 {}）",
            output.status.code().unwrap_or(-1)
        )));
    }
    crate::remote_guard::hide_card(app);
    Ok(RemoteHostView::stopped())
}

#[cfg(windows)]
fn suppress_autostart() {
    use std::os::windows::process::CommandExt;
    // 主机默认会写 HKCU Run 自启动项；由 BinTier 统一管理，不让它自行开机启动。
    let _ = Command::new("reg")
        .args([
            "add",
            r"HKCU\Software\TailRemote",
            "/v",
            "ConfiguredLoginItem",
            "/t",
            "REG_DWORD",
            "/d",
            "1",
            "/f",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(not(windows))]
fn suppress_autostart() {}

#[cfg(windows)]
fn ensure_firewall_before_start(exe: &Path) -> Result<(), IpcError> {
    if firewall_rule_exists() {
        return Ok(());
    }
    if bin_platform::is_elevated() {
        return if install_firewall_rule(exe) {
            Ok(())
        } else {
            Err(IpcError::internal("无法配置远程桌面防火墙规则"))
        };
    }
    // 由 BinTier 自己请求 UAC（提示里显示的是 BinTier，而不是内置主机），
    // 避免 Windows 防火墙弹窗把第三方主机名暴露给用户。
    bin_platform::relaunch_elevated_with_args(&[FIREWALL_HELPER_ARG]).map_err(|_| {
        IpcError::new(
            "B1900",
            "需要管理员授权后才能开启本机共享",
            "在 Windows 提示中点击「是」，然后重试一次",
        )
    })?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if firewall_rule_exists() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(IpcError::new(
        "B1900",
        "需要管理员授权后才能开启本机共享",
        "在 Windows 提示中点击「是」，然后重试一次",
    ))
}

#[cfg(not(windows))]
fn ensure_firewall_before_start(_exe: &Path) -> Result<(), IpcError> {
    Ok(())
}

#[cfg(windows)]
fn firewall_rule_exists() -> bool {
    use std::os::windows::process::CommandExt;
    let name = format!("name={FIREWALL_RULE_NAME}");
    Command::new("netsh")
        .args(["advfirewall", "firewall", "show", "rule", &name])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn install_firewall_rule(exe: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let name = format!("name={FIREWALL_RULE_NAME}");
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &name])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let program = format!("program=\"{}\"", exe.display());
    Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &name,
            "dir=in",
            "action=allow",
            &program,
            "enable=yes",
            "profile=any",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::view_from_status;

    #[test]
    fn parses_running_status_with_direct_link() {
        let text = "Device:   Host\nStatus:   Ready\nDirect:   enabled (port 7444)\n  - http://192.168.1.20:7444/t/ABC123\n";
        let view = view_from_status(true, text, true);
        assert!(view.running && view.managed);
        assert_eq!(view.address.as_deref(), Some("http://192.168.1.20:7444"));
        assert_eq!(view.code.as_deref(), Some("ABC123"));
        assert_eq!(
            view.link.as_deref(),
            Some("http://192.168.1.20:7444/t/ABC123")
        );
    }

    #[test]
    fn stopped_status_has_no_link() {
        let view = view_from_status(false, "Status:   Not running\n", false);
        assert!(!view.running);
        assert!(view.link.is_none());
    }

    #[test]
    fn parses_long_token_query_link() {
        let text = "Status:   Ready\n  - http://192.168.1.20:7444/?token=0123456789abcdef\n";
        let view = view_from_status(true, text, false);
        assert_eq!(view.address.as_deref(), Some("http://192.168.1.20:7444"));
        assert_eq!(view.code.as_deref(), Some("0123456789abcdef"));
    }
}
