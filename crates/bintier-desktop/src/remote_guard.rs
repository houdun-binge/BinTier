//! 被控提示卡片与远程会话监测。
//!
//! 主机运行期间定时读取 `tailremote status`：有已连接会话时在桌面右下角显示
//! 置顶小卡片（控制人 / 内网地址 / 连接延迟），没有会话或主机停止时隐藏。
//! 控制人地址取自本机 Direct 端口（7444）上已建立的入站 TCP 连接，延迟用
//! ICMP 回显测量，显示名尝试反查 DNS，取不到时显示「未知设备」。

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

use crate::remote_host;

const CARD_LABEL: &str = "remote-controlled-card";
const CARD_WIDTH: f64 = 320.0;
const CARD_HEIGHT: f64 = 132.0;
const POLL_INTERVAL: Duration = Duration::from_millis(1200);

static MONITOR_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct GuardInfo {
    name: Option<String>,
    address: Option<String>,
    latency_ms: Option<u32>,
}

enum Poll {
    /// 主机没在运行（或已经停止）。
    Stopped,
    /// 主机在运行，但没有已连接的被控会话。
    Idle,
    /// 有会话正在控制本机。
    Active(GuardInfo),
}

/// 主机开始运行后调用；重复调用不会起第二个监测线程。
pub fn ensure_monitor(app: &AppHandle) {
    if MONITOR_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("remote-guard".into())
        .spawn(move || monitor_loop(app));
    if spawned.is_err() {
        MONITOR_RUNNING.store(false, Ordering::SeqCst);
    }
}

/// 隐藏被控卡片（主机停止、退出时调用）。
pub fn hide_card(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(CARD_LABEL) {
        let _ = window.hide();
    }
}

fn monitor_loop(app: AppHandle) {
    loop {
        match poll_sessions(&app) {
            Poll::Stopped => {
                hide_card(&app);
                break;
            }
            Poll::Idle => hide_card(&app),
            Poll::Active(info) => update_card(&app, &info),
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    MONITOR_RUNNING.store(false, Ordering::SeqCst);
}

fn poll_sessions(app: &AppHandle) -> Poll {
    let Ok(exe) = remote_host::host_exe(app) else {
        return Poll::Stopped;
    };
    let Ok(output) = remote_host::host_command(&exe).arg("status").output() else {
        return Poll::Stopped;
    };
    if !output.status.success() {
        return Poll::Stopped;
    }
    let text = remote_host::decode(&output);
    if connected_sessions(&text) == 0 {
        return Poll::Idle;
    }

    let peer = pick_peer(&established_peers(remote_host::DIRECT_PORT));
    let (name, address, latency_ms) = match peer {
        Some(ip) => (
            resolve_name(ip),
            Some(ip.to_string()),
            ping_latency(ip),
        ),
        None => (None, None, None),
    };
    Poll::Active(GuardInfo {
        name,
        address,
        latency_ms,
    })
}

fn update_card(app: &AppHandle, info: &GuardInfo) {
    let payload = match serde_json::to_string(info) {
        Ok(payload) => payload,
        Err(_) => return,
    };
    let app_for_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_for_main.get_webview_window(CARD_LABEL) {
            let script = format!("window.__setRemoteCard && window.__setRemoteCard({payload});");
            let _ = window.eval(&script);
            let _ = window.show();
            return;
        }
        match build_card(&app_for_main, &payload) {
            Ok(window) => {
                let _ = window.show();
            }
            Err(error) => {
                crate::logging::log("WARN", &format!("被控提示卡片创建失败：{error}"));
            }
        }
    });
}

fn build_card(app: &AppHandle, payload: &str) -> tauri::Result<tauri::WebviewWindow> {
    let init = format!("window.__pendingRemoteCard = {payload};");
    let window = WebviewWindowBuilder::new(
        app,
        CARD_LABEL,
        WebviewUrl::App("remote-card.html".into()),
    )
    .title("BinTier 被控提示")
    .inner_size(CARD_WIDTH, CARD_HEIGHT)
    .decorations(false)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .focused(false)
    .focusable(false)
    .transparent(true)
    .visible(false)
    .initialization_script(&init)
    .build()?;
    position_card(&window);
    let _ = window.set_ignore_cursor_events(true);
    Ok(window)
}

fn position_card(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let area = monitor.work_area();
    let Ok(size) = window.outer_size() else {
        return;
    };
    let margin = (16.0 * monitor.scale_factor()).round() as i32;
    let x = area.position.x + area.size.width as i32 - size.width as i32 - margin;
    let y = area.position.y + area.size.height as i32 - size.height as i32 - margin;
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

/// 解析 `tailremote status` 里的 Sessions 段，数出 connected 的会话数。
fn connected_sessions(text: &str) -> usize {
    let mut in_sessions = false;
    let mut count = 0;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Sessions:") {
            if rest.trim().eq_ignore_ascii_case("none") {
                return 0;
            }
            in_sessions = true;
            continue;
        }
        if !in_sessions {
            continue;
        }
        if trimmed.starts_with("- ") {
            if trimmed.contains("connected") {
                count += 1;
            }
        } else if !trimmed.is_empty() {
            in_sessions = false;
        }
    }
    count
}

/// 多张连接里优先挑非回环地址（真正的控制端），否则退回回环地址。
fn pick_peer(peers: &[IpAddr]) -> Option<IpAddr> {
    peers
        .iter()
        .copied()
        .find(|ip| !ip.is_loopback())
        .or_else(|| peers.first().copied())
}

fn resolve_name(ip: IpAddr) -> Option<String> {
    static CACHE: OnceLock<Mutex<HashMap<IpAddr, Option<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&ip) {
            return hit.clone();
        }
    }
    let name = reverse_lookup(ip);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(ip, name.clone());
    }
    name
}

#[cfg(windows)]
fn reverse_lookup(ip: IpAddr) -> Option<String> {
    win::reverse_lookup(ip)
}

#[cfg(not(windows))]
fn reverse_lookup(_ip: IpAddr) -> Option<String> {
    None
}

/// 用系统 `ping` 测到控制端的往返延迟（毫秒）。
///
/// 不用 `IcmpSendEcho`：在装了 TUN/代理的机器上它选不到正确的出接口，会直接
/// 超时；`ping.exe` 与系统网络栈一致，中英文输出都能按 `=<数字>ms` 解析。
fn ping_latency(ip: IpAddr) -> Option<u32> {
    use std::process::Command;
    let mut command = Command::new("ping");
    if ip.is_ipv6() {
        command.arg("-6");
    }
    command.args(["-n", "1", "-w", "800", &ip.to_string()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    parse_ping_ms(&String::from_utf8_lossy(&output.stdout))
}

fn parse_ping_ms(text: &str) -> Option<u32> {
    for (index, _) in text.match_indices("ms") {
        let before = text[..index].trim_end();
        let digits_len = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits_len == 0 || digits_len == before.len() {
            continue;
        }
        let number = &before[before.len() - digits_len..];
        let sep = before[..before.len() - digits_len].trim_end().chars().last();
        if sep == Some('<') {
            return Some(0);
        }
        if sep == Some('=') {
            if let Ok(value) = number.parse::<u32>() {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(windows)]
fn established_peers(port: u16) -> Vec<IpAddr> {
    win::established_peers(port)
}

#[cfg(not(windows))]
fn established_peers(_port: u16) -> Vec<IpAddr> {
    Vec::new()
}

#[cfg(windows)]
mod win {
    use std::ffi::{c_char, c_void, CStr};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    #[allow(non_snake_case)]
    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedTcpTable(
            tcp_table: *mut c_void,
            size: *mut u32,
            order: i32,
            af: u32,
            table_class: u32,
            reserved: u32,
        ) -> u32;
    }

    #[allow(non_snake_case)]
    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAStartup(version: u16, data: *mut c_void) -> i32;
        fn WSACleanup() -> i32;
        fn getnameinfo(
            name: *const c_void,
            name_len: i32,
            host: *mut c_char,
            host_len: u32,
            service: *mut c_char,
            service_len: u32,
            flags: i32,
        ) -> i32;
    }

    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    const TCP_TABLE_OWNER_PID_CONNECTIONS: u32 = 4;
    const MIB_TCP_STATE_ESTAB: u32 = 5;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const NO_ERROR: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcpRow {
        state: u32,
        local_addr: u32,
        local_port: u32,
        remote_addr: u32,
        remote_port: u32,
        owning_pid: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcp6Row {
        local_addr: [u8; 16],
        local_scope: u32,
        local_port: u32,
        remote_addr: [u8; 16],
        remote_scope: u32,
        remote_port: u32,
        state: u32,
        owning_pid: u32,
    }

    #[repr(C)]
    struct SockAddrIn {
        family: u16,
        port: u16,
        addr: u32,
        zero: [u8; 8],
    }

    #[repr(C)]
    struct SockAddrIn6 {
        family: u16,
        port: u16,
        flowinfo: u32,
        addr: [u8; 16],
        scope_id: u32,
    }

    fn tcp_table(af: u32) -> Option<Vec<u8>> {
        let mut size: u32 = 0;
        unsafe {
            let probe = GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                af,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            );
            if probe == NO_ERROR && size == 0 {
                return None;
            }
            if probe != ERROR_INSUFFICIENT_BUFFER || size == 0 {
                return None;
            }
            let mut buffer = vec![0u8; size as usize];
            let result = GetExtendedTcpTable(
                buffer.as_mut_ptr() as *mut c_void,
                &mut size,
                0,
                af,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            );
            if result != NO_ERROR {
                return None;
            }
            buffer.truncate(size as usize);
            Some(buffer)
        }
    }

    fn port_of(field: u32) -> u16 {
        u16::from_be((field & 0xffff) as u16)
    }

    pub fn established_peers(port: u16) -> Vec<IpAddr> {
        let mut peers = Vec::new();

        if let Some(buffer) = tcp_table(AF_INET) {
            if buffer.len() >= 4 {
                let count = u32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
                let row_size = std::mem::size_of::<MibTcpRow>();
                for index in 0..count {
                    let offset = 4 + index * row_size;
                    if offset + row_size > buffer.len() {
                        break;
                    }
                    let row = unsafe {
                        std::ptr::read_unaligned(buffer.as_ptr().add(offset) as *const MibTcpRow)
                    };
                    if row.state != MIB_TCP_STATE_ESTAB || port_of(row.local_port) != port {
                        continue;
                    }
                    if port_of(row.remote_port) == 0 {
                        continue;
                    }
                    let ip = Ipv4Addr::from(u32::from_be(row.remote_addr));
                    if !ip.is_unspecified() {
                        peers.push(IpAddr::V4(ip));
                    }
                }
            }
        }

        if let Some(buffer) = tcp_table(AF_INET6) {
            if buffer.len() >= 4 {
                let count = u32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
                let row_size = std::mem::size_of::<MibTcp6Row>();
                for index in 0..count {
                    let offset = 4 + index * row_size;
                    if offset + row_size > buffer.len() {
                        break;
                    }
                    let row = unsafe {
                        std::ptr::read_unaligned(buffer.as_ptr().add(offset) as *const MibTcp6Row)
                    };
                    if row.state != MIB_TCP_STATE_ESTAB || port_of(row.local_port) != port {
                        continue;
                    }
                    if port_of(row.remote_port) == 0 {
                        continue;
                    }
                    let ip = Ipv6Addr::from(row.remote_addr);
                    if !ip.is_unspecified() {
                        peers.push(IpAddr::V6(ip));
                    }
                }
            }
        }

        peers.sort();
        peers.dedup();
        peers
    }

    pub fn reverse_lookup(ip: IpAddr) -> Option<String> {
        let mut wsa = [0u64; 64];
        if unsafe { WSAStartup(0x0202, wsa.as_mut_ptr() as *mut c_void) } != 0 {
            return None;
        }
        let result = if ip.is_ipv4() {
            let v4 = match ip {
                IpAddr::V4(v4) => v4,
                IpAddr::V6(_) => unreachable!(),
            };
            let sa = SockAddrIn {
                family: AF_INET as u16,
                port: 0,
                addr: u32::from_ne_bytes(v4.octets()),
                zero: [0; 8],
            };
            lookup(&sa as *const SockAddrIn as *const c_void, std::mem::size_of::<SockAddrIn>() as i32)
        } else {
            let v6 = match ip {
                IpAddr::V6(v6) => v6,
                IpAddr::V4(_) => unreachable!(),
            };
            let sa = SockAddrIn6 {
                family: AF_INET6 as u16,
                port: 0,
                flowinfo: 0,
                addr: v6.octets(),
                scope_id: 0,
            };
            lookup(&sa as *const SockAddrIn6 as *const c_void, std::mem::size_of::<SockAddrIn6>() as i32)
        };
        unsafe {
            WSACleanup();
        }
        result
    }

    fn lookup(sa: *const c_void, len: i32) -> Option<String> {
        let mut host = [0 as c_char; 256];
        let rc = unsafe {
            getnameinfo(
                sa,
                len,
                host.as_mut_ptr(),
                host.len() as u32,
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        if rc != 0 {
            return None;
        }
        let name = unsafe { CStr::from_ptr(host.as_ptr()) }.to_string_lossy().trim().to_string();
        if name.is_empty() || name.parse::<IpAddr>().is_ok() {
            return None;
        }
        Some(name)
    }

}

#[cfg(test)]
mod tests {
    use super::{connected_sessions, parse_ping_ms, pick_peer};
    use std::net::{IpAddr, Ipv4Addr};

    const CONNECTED: &str = "Device:   Jayce\r\nStatus:   Ready\r\nSessions:\r\n  - 1920x1080, 120fps, h264_mf, wgc, hlsl_bt709, direct, connected, frames=8\r\nPeers:    unavailable (Tailscale isn't installed.)\r\n";

    #[test]
    fn counts_connected_sessions() {
        assert_eq!(connected_sessions(CONNECTED), 1);
    }

    #[test]
    fn none_means_zero_sessions() {
        let text = "Status:   Ready\nSessions: none\nPeers:    unavailable\n";
        assert_eq!(connected_sessions(text), 0);
    }

    #[test]
    fn connecting_session_is_not_counted() {
        let text = "Sessions:\n  - 1920x1080, 60fps, h264_mf, wgc, direct, connecting, frames=0\n";
        assert_eq!(connected_sessions(text), 0);
    }

    #[test]
    fn prefers_remote_peer_over_loopback() {
        let loopback = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        let lan = IpAddr::V4(Ipv4Addr::new(10, 103, 67, 217));
        assert_eq!(pick_peer(&[loopback, lan]), Some(lan));
        assert_eq!(pick_peer(&[loopback]), Some(loopback));
        assert_eq!(pick_peer(&[]), None);
    }

    #[test]
    fn parses_ping_latency_in_english_and_chinese() {
        let en = "Reply from 10.0.0.2: bytes=32 time=12ms TTL=128";
        let cn = "来自 10.0.0.2 的回复: 字节=32 时间=7ms TTL=128";
        let sub_ms = "Reply from 10.0.0.2: bytes=32 time<1ms TTL=128";
        assert_eq!(parse_ping_ms(en), Some(12));
        assert_eq!(parse_ping_ms(cn), Some(7));
        assert_eq!(parse_ping_ms(sub_ms), Some(0));
        assert_eq!(parse_ping_ms("Request timed out."), None);
    }
}
