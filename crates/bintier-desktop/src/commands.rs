//! Tauri 命令层。
//!
//! 每个命令都是**三行以内**：取状态 → 调 `Backend` → 返回。所有判断都在
//! `bin-ipc` 里，这里一旦出现 `if`，说明语义放错了层。
//!
//! 约定：
//! - 返回值一律 `Result<T, IpcError>`，前端拿到的是 `{code, message, hint}`；
//! - 参数用 camelCase（Tauri 2 默认把 JS 的 `instanceId` 映射到 `instance_id`）；
//! - 不在这里 `spawn` 子进程、不在这里读磁盘。

use std::sync::Mutex;

use tauri::{Emitter, Manager, State, WebviewUrl};

use bin_config::{InstanceKind, ListenersSection};
use bin_state::InstanceState;
use bin_ipc::{
    AclRuleView, AddServerInput, AddServiceInput, ApplyAclView, CreateInstanceInput,
    DashboardView, DiagnosticsView, DownloadKernelInput, ImportKernelInput, InstanceDetailView, InstanceView,
    IpcError, KernelProgress, KernelView, LogTail, MemberInviteView, MemberView, MetricsView,
    NetworkView, NodeView, PreflightReport, PurgeEventsView, RemoteKernelView, RoutesView,
    ServerView, ServiceView, SettingsView, ShareLinkView, SystemView, TopologyView,
    UpdateInstanceInput, UpdateServerInput, UpdateServiceInput, UpdateSettingsInput,
    UpsertAclRuleInput, UpsertMemberInput, UpsertNetworkInput, VerifyView,
};

use crate::AppState;

/// 通用入口：`name + JSON`，与 `bin_ipc::dispatch` 完全同一张表。
///
/// 类型化命令是糖；这条是兜底。前端新增一个按钮时如果忘了加薄壳，
/// 走这里也不会 404，且错误码与 CLI 一致。
#[tauri::command]
pub fn dispatch_cmd(
    state: State<'_, AppState>,
    name: String,
    args: Option<serde_json::Value>,
) -> Result<serde_json::Value, IpcError> {
    bin_ipc::dispatch(&state.backend, &name, args.unwrap_or_default())
}

// -- 系统 -------------------------------------------------------------------

#[tauri::command]
pub fn system_info(state: State<'_, AppState>) -> Result<SystemView, IpcError> {
    state.backend.system_info()
}

/// 设置页读全局开关（开机自启、启动恢复、日志保留）。
#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<SettingsView, IpcError> {
    state.backend.settings()
}

/// 增量保存设置。只传改动的字段，没传的保持原值。
#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    input: UpdateSettingsInput,
) -> Result<SettingsView, IpcError> {
    state.backend.update_settings(input)
}

/// 生成实例分享链接。`includeSecret = true` 时由后端读凭据并打包进链接。
#[tauri::command]
pub fn share_instance(
    state: State<'_, AppState>,
    instance_id: String,
    include_secret: Option<bool>,
) -> Result<ShareLinkView, IpcError> {
    state.backend
        .share_instance(&instance_id, include_secret.unwrap_or(false))
}

/// 新建实例对话框的默认值来源（前端不要硬编码 11010）。
#[tauri::command]
pub fn listener_defaults() -> ListenersSection {
    bin_ipc::default_listeners()
}

/// 全部服务：档案 + 目标实例的现名与运行状态。
#[tauri::command]
pub fn list_services(state: State<'_, AppState>) -> Result<Vec<ServiceView>, IpcError> {
    state.backend.services()
}

#[tauri::command]
pub fn add_service(
    state: State<'_, AppState>,
    input: AddServiceInput,
) -> Result<Vec<ServiceView>, IpcError> {
    state.backend.add_service(input)
}

#[tauri::command]
pub fn update_service(
    state: State<'_, AppState>,
    service_id: String,
    input: UpdateServiceInput,
) -> Result<Vec<ServiceView>, IpcError> {
    state.backend.update_service(&service_id, input)
}

#[tauri::command]
pub fn remove_service(
    state: State<'_, AppState>,
    service_id: String,
) -> Result<Vec<ServiceView>, IpcError> {
    state.backend.remove_service(&service_id)
}

/// 用系统自带客户端打开服务（浏览器 / mstsc / ssh / 资源管理器）。
///
/// 「拉起进程」属于平台层，这里只取档案再转交 `bin_platform::open_service`。
#[tauri::command]
pub fn open_service(
    state: State<'_, AppState>,
    service_id: String,
) -> Result<String, IpcError> {
    let s = state.backend.service(&service_id)?;
    bin_platform::open_service(s.kind.as_str(), &s.host, s.port, &s.username)
        .map_err(|e| IpcError::internal(e.to_string()))
}

/// 「复制地址」的文本：与打开逻辑共用同一份拼装规则。
#[tauri::command]
pub fn service_copy_text(
    state: State<'_, AppState>,
    service_id: String,
) -> Result<String, IpcError> {
    let s = state.backend.service(&service_id)?;
    Ok(bin_platform::service_clipboard_text(
        s.kind.as_str(),
        &s.host,
        s.port,
        &s.username,
    ))
}

// -- ACL（本机防火墙代偿） ---------------------------------------------------

#[tauri::command]
pub fn list_acl_rules(state: State<'_, AppState>) -> Result<Vec<AclRuleView>, IpcError> {
    state.backend.acl_rules()
}

#[tauri::command]
pub fn upsert_acl_rule(
    state: State<'_, AppState>,
    rule_id: Option<String>,
    input: UpsertAclRuleInput,
) -> Result<Vec<AclRuleView>, IpcError> {
    state.backend.upsert_acl_rule(rule_id.as_deref(), input)
}

#[tauri::command]
pub fn remove_acl_rule(
    state: State<'_, AppState>,
    rule_id: String,
) -> Result<Vec<AclRuleView>, IpcError> {
    state.backend.remove_acl_rule(&rule_id)
}

#[tauri::command]
pub fn preview_acl(state: State<'_, AppState>) -> Result<String, IpcError> {
    state.backend.preview_acl()
}

#[tauri::command]
pub fn apply_acl(state: State<'_, AppState>) -> Result<ApplyAclView, IpcError> {
    state.backend.apply_acl()
}

// -- 成员 ---------------------------------------------------------------

#[tauri::command]
pub fn list_members(state: State<'_, AppState>) -> Result<Vec<MemberView>, IpcError> {
    state.backend.members()
}

#[tauri::command]
pub fn upsert_member(
    state: State<'_, AppState>,
    member_id: Option<String>,
    input: UpsertMemberInput,
) -> Result<Vec<MemberView>, IpcError> {
    state.backend.upsert_member(member_id.as_deref(), input)
}

#[tauri::command]
pub fn remove_member(
    state: State<'_, AppState>,
    member_id: String,
) -> Result<Vec<MemberView>, IpcError> {
    state.backend.remove_member(&member_id)
}

#[tauri::command]
pub fn invite_member(
    state: State<'_, AppState>,
    member_id: String,
    instance_id: String,
    include_secret: Option<bool>,
) -> Result<MemberInviteView, IpcError> {
    state.backend.invite_member(
        &member_id,
        &instance_id,
        include_secret.unwrap_or(false),
    )
}

// -- 诊断 ---------------------------------------------------------------

#[tauri::command]
pub fn export_diagnostics(state: State<'_, AppState>) -> Result<DiagnosticsView, IpcError> {
    state.backend.export_diagnostics()
}

#[tauri::command]
pub fn open_diagnostics_dir(state: State<'_, AppState>) -> Result<(), IpcError> {
    let dir = state.backend.diagnostics_dir();
    bin_platform::open_folder(std::path::Path::new(&dir))
        .map_err(|e| IpcError::internal(e.to_string()))
}

/// 打开应用日志目录（`<base>/logs`）。
#[tauri::command]
pub fn open_logs_dir() -> Result<(), IpcError> {
    let dir = crate::logging::dir()
        .ok_or_else(|| IpcError::internal("日志目录未初始化（数据目录不可用）"))?;
    bin_platform::open_folder(&dir).map_err(|e| IpcError::internal(e.to_string()))
}

/// 打开 GitHub Releases 页面（更新下载入口）。
#[tauri::command]
pub fn open_releases_page() -> Result<(), IpcError> {
    bin_platform::open_url("https://github.com/houdun-binge/bintier/releases/latest")
        .map_err(|e| IpcError::internal(e.to_string()))
}

/// 当前构建是否带自动更新插件（CI 构建为 true，本地 shim 构建为 false）。
#[tauri::command]
pub fn updater_enabled() -> bool {
    cfg!(feature = "updater")
}

// -- 远程桌面 ----------------------------------------------------------------

const REMOTE_DESKTOP_LABEL: &str = "remote-desktop";

/// 远程查看器允许停留的源。换一个地址时先更新它，再导航已有窗口。
#[derive(Debug, Clone, PartialEq, Eq)]
struct RemoteOrigin {
    scheme: String,
    host: String,
    port: u16,
}

impl RemoteOrigin {
    fn from_url(url: &tauri::Url) -> Result<Self, IpcError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(IpcError::bad_input(
                "远程桌面只支持 http / https 地址",
                "填写对方的 IP、主机名或分享链接",
            ));
        }
        let host = url
            .host_str()
            .filter(|host| !host.is_empty())
            .ok_or_else(|| {
                IpcError::bad_input("远程桌面地址缺少主机名", "填写 IP 或主机名后重试")
            })?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(IpcError::bad_input(
                "远程桌面地址不能包含用户名或密码",
                "删掉地址里的用户名和密码，把访问口令填到口令栏",
            ));
        }
        let port = url
            .port_or_known_default()
            .ok_or_else(|| IpcError::bad_input("远程桌面端口无效", "检查地址中的端口号"))?;
        Ok(Self {
            scheme: url.scheme().to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    fn allows(&self, url: &tauri::Url) -> bool {
        // WebView2 初始化时可能先经过 about:blank。
        if url.scheme() == "about" && url.path() == "blank" {
            return true;
        }
        url.scheme().eq_ignore_ascii_case(&self.scheme)
            && url
                .host_str()
                .map(|host| host.eq_ignore_ascii_case(&self.host))
                .unwrap_or(false)
            && url.port_or_known_default() == Some(self.port)
    }
}

/// 当前已连接 EasyTier 网络允许远程桌面访问的虚拟局域网。
///
/// 只用于校验目标地址：网段内的 IPv4、当前拓扑里出现过的设备地址与主机名放行，
/// 其余（公网、Wi-Fi、其它网段、陌生域名、IPv6）一律拒绝。
#[derive(Debug, Clone)]
struct RemoteLanScope {
    network: u32,
    mask: u32,
    hostnames: Vec<String>,
    peers: Vec<u32>,
}

impl RemoteLanScope {
    fn parse(cidr: &str) -> Option<Self> {
        let (addr, prefix) = cidr.trim().split_once('/')?;
        let address = parse_ipv4(addr)?;
        let prefix: u32 = prefix.trim().parse().ok()?;
        if !(1..=32).contains(&prefix) {
            return None;
        }
        let mask = if prefix == 32 { u32::MAX } else { u32::MAX << (32 - prefix) };
        Some(Self {
            network: address & mask,
            mask,
            hostnames: Vec::new(),
            peers: Vec::new(),
        })
    }

    fn with_hosts(
        mut self,
        hostnames: impl IntoIterator<Item = String>,
        peers: impl IntoIterator<Item = String>,
    ) -> Self {
        self.hostnames = hostnames
            .into_iter()
            .map(|name| name.trim().trim_end_matches('.').to_ascii_lowercase())
            .filter(|name| !name.is_empty())
            .collect();
        self.peers = peers
            .into_iter()
            .filter_map(|ip| parse_ipv4(&ip))
            .collect();
        self
    }

    fn allows(&self, host: &str) -> bool {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if let Some(ip) = parse_ipv4(&host) {
            return (ip & self.mask) == self.network || self.peers.contains(&ip);
        }
        // EasyTier 虚拟局域网是 IPv4；IPv6 字面量和陌生域名都不在范围内。
        if host.is_empty() || host.contains(':') {
            return false;
        }
        self.hostnames.iter().any(|name| name == &host)
    }
}

fn parse_ipv4(text: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut count = 0;
    for part in text.trim().split('.') {
        count += 1;
        if part.is_empty() || part.len() > 3 {
            return None;
        }
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // 拒绝 010 这类前导零写法，避免系统按八进制解析。
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        let octet: u32 = part.parse().ok()?;
        if octet > 255 {
            return None;
        }
        value = (value << 8) | octet;
    }
    if count != 4 {
        return None;
    }
    Some(value)
}

/// 远程桌面只能连接当前已运行 EasyTier TUN 实例所在虚拟局域网里的设备。
fn ensure_remote_target(backend: &bin_ipc::Backend, host: &str) -> Result<(), IpcError> {
    let instances = backend.list_instances()?;
    let running: Vec<&InstanceView> = instances
        .iter()
        .filter(|item| item.kind == InstanceKind::Tun && item.status.state == InstanceState::Running)
        .collect();
    if running.is_empty() {
        return Err(IpcError::bad_input(
            "请先连接 EasyTier 网络，再使用远程桌面",
            "在首页连接一个 EasyTier 网络后重试",
        ));
    }
    let mut any_scope = false;
    for instance in running {
        let Ok(detail) = backend.instance_detail(&instance.id) else {
            continue;
        };
        let Some(node) = detail.node.as_ref() else {
            continue;
        };
        let Some(cidr) = node.0.ipv4_cidr.as_deref() else {
            continue;
        };
        let Some(scope) = RemoteLanScope::parse(cidr) else {
            continue;
        };
        let hostnames = std::iter::once(node.0.hostname.clone().unwrap_or_default())
            .chain(detail.topology.peers.iter().filter_map(|peer| peer.hostname.clone()));
        let peers = detail
            .topology
            .peers
            .iter()
            .filter_map(|peer| peer.ipv4.clone());
        let scope = scope.with_hosts(hostnames, peers);
        any_scope = true;
        if scope.allows(host) {
            return Ok(());
        }
    }
    if !any_scope {
        return Err(IpcError::bad_input(
            "EasyTier 网络尚未就绪，请稍后重试",
            "等实例拿到虚拟地址后再打开远程桌面",
        ));
    }
    Err(IpcError::bad_input(
        "只能连接当前 EasyTier 网络内的设备",
        "填写当前 EasyTier 虚拟网段内的设备地址",
    ))
}

/// 「远程桌面」窗口当前允许的源。窗口的导航回调从这里读取，避免把远端
/// 查看器导航到任意站点。
#[derive(Default)]
pub struct RemoteDesktopState(Mutex<Option<RemoteOrigin>>);

const REMOTE_FPS_CAPS: [u16; 3] = [60, 90, 120];

/// 校验界面传入的帧率上限：0 = 自动（最高 120），其余只接受 60 / 90 / 120。
fn normalize_remote_fps_cap(fps_cap: Option<u16>) -> Result<u16, IpcError> {
    let cap = fps_cap.unwrap_or(0);
    if cap == 0 || REMOTE_FPS_CAPS.contains(&cap) {
        Ok(cap)
    } else {
        Err(IpcError::bad_input(
            "远程桌面帧率上限无效",
            "可选自动、60、90 或 120 fps",
        ))
    }
}

/// 把界面选的帧率/省流设置挂到片段里，供远程窗口的初始化脚本读取。
fn with_viewer_prefs(mut url: tauri::Url, fps_cap: u16, data_saver: bool) -> tauri::Url {
    let saver = if data_saver { "1" } else { "0" };
    url.set_fragment(Some(&format!("bt-fps={fps_cap}&bt-saver={saver}")));
    url
}

/// 在独立的 WebView2 窗口里打开 TailRemote 浏览器查看器。
///
/// 不复制 TailRemote 的任何代码，也不把访问口令写入配置或日志。远程窗口
/// 不在 capabilities 的窗口列表里，因此拿不到 BinTier 的 Tauri 权限。
/// `fps_cap` 为 0 表示自动（最高 120 fps），`data_saver` 为省流模式（30 fps）。
#[tauri::command]
pub async fn open_remote_desktop(
    app: tauri::AppHandle,
    backend: State<'_, AppState>,
    state: State<'_, RemoteDesktopState>,
    url: String,
    fps_cap: Option<u16>,
    data_saver: Option<bool>,
) -> Result<(), IpcError> {
    let fps_cap = normalize_remote_fps_cap(fps_cap)?;
    let parsed = tauri::Url::parse(url.trim()).map_err(|_| {
        IpcError::bad_input("远程桌面地址无效", "填写 IP、主机名或分享链接")
    })?;
    let origin = RemoteOrigin::from_url(&parsed)?;
    let backend_arc = std::sync::Arc::clone(&backend.backend);
    let host = origin.host.clone();
    tauri::async_runtime::spawn_blocking(move || ensure_remote_target(&backend_arc, &host))
        .await
        .map_err(|e| IpcError::internal(format!("远程桌面目标校验失败：{e}")))??;
    let target = with_viewer_prefs(parsed, fps_cap, data_saver.unwrap_or(false));

    *state
        .0
        .lock()
        .map_err(|_| IpcError::internal("远程桌面状态锁失效"))? = Some(origin.clone());

    if let Some(window) = app.get_webview_window(REMOTE_DESKTOP_LABEL) {
        window
            .navigate(target)
            .map_err(|e| IpcError::internal(format!("打开远程桌面失败：{e}")))?;
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    let nav_app = app.clone();
    let window = tauri::WebviewWindowBuilder::new(
        &app,
        REMOTE_DESKTOP_LABEL,
        WebviewUrl::External(target),
    )
    .title("BinTier 远程桌面")
    .inner_size(1280.0, 800.0)
    .min_inner_size(720.0, 480.0)
    .center()
    .initialization_script(
        r#"(() => {
          const parsePrefs = () => {
            try {
              const raw = (location.hash || '').replace(/^#/, '');
              if (raw) {
                const params = new URLSearchParams(raw);
                if (params.has('bt-fps') || params.has('bt-saver')) {
                  const prefs = {
                    fpsCap: Number(params.get('bt-fps') || 0) || 0,
                    dataSaver: params.get('bt-saver') === '1',
                  };
                  try { localStorage.setItem('bintier.remote.viewer', JSON.stringify(prefs)); } catch {}
                  return prefs;
                }
              }
            } catch {}
            try {
              const stored = JSON.parse(localStorage.getItem('bintier.remote.viewer') || 'null');
              if (stored && typeof stored === 'object') return stored;
            } catch {}
            return null;
          };

          const prefs = parsePrefs();

          const applyUi = () => {
            if (!document.getElementById('bintier-remote-brand')) {
              const style = document.createElement('style');
              style.id = 'bintier-remote-brand';
              style.textContent = '.connectionBrand{display:none !important;}';
              (document.head || document.documentElement)?.appendChild(style);
            }
            document.title = 'BinTier 远程桌面';
            const head = document.head || document.documentElement;
            if (head && !window.__bintierTitleWatch) {
              window.__bintierTitleWatch = true;
              new MutationObserver(() => {
                if (document.title !== 'BinTier 远程桌面') document.title = 'BinTier 远程桌面';
              }).observe(head, { subtree: true, childList: true, characterData: true });
            }
          };
          if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', applyUi);
          else applyUi();

          if (!prefs) return;

          try {
            const origGetItem = Storage.prototype.getItem;
            Storage.prototype.getItem = function (key) {
              const value = origGetItem.call(this, key);
              if (this === window.localStorage && typeof key === 'string' && key.indexOf('tailremote.display.') === 0) {
                let stored = {};
                try { stored = JSON.parse(value || '{}') || {}; } catch { stored = {}; }
                if (typeof prefs.dataSaver === 'boolean') stored.dataSaver = prefs.dataSaver;
                return JSON.stringify(stored);
              }
              return value;
            };
          } catch {}

          try {
            const cap = Number(prefs.fpsCap) || 0;
            if (cap > 0) {
              const origFetch = window.fetch.bind(window);
              window.fetch = (input, init) => {
                try {
                  if (init && typeof init.body === 'string') {
                    const rawUrl = typeof input === 'string' ? input : (input && input.url) || '';
                    const path = new URL(rawUrl, location.href).pathname;
                    if (path === '/api/offer' || /^\/api\/sessions\/[^/]+\/(?:stream|display)$/.test(path)) {
                      const body = JSON.parse(init.body);
                      if (body && typeof body.fps === 'number' && body.fps > cap) {
                        body.fps = cap;
                        init = Object.assign({}, init, { body: JSON.stringify(body) });
                      }
                    }
                  }
                } catch {}
                return origFetch(input, init);
              };
            }
          } catch {}
        })();"#,
    )
    .on_navigation(move |next| {
        nav_app
            .try_state::<RemoteDesktopState>()
            .and_then(|state| state.0.lock().ok().and_then(|guard| guard.clone()))
            .map(|allowed| allowed.allows(next))
            .unwrap_or(false)
    })
    .build()
    .map_err(|e| IpcError::internal(format!("创建远程桌面窗口失败：{e}")))?;

    let _ = window.show();
    let _ = window.set_focus();
    Ok(())
}

/// 总览页聚合。一次调用覆盖所有实例，避免前端 3N 次调用。
#[tauri::command]
pub fn dashboard_summary(
    state: State<'_, AppState>,
    fast: Option<bool>,
) -> Result<DashboardView, IpcError> {
    state.backend.dashboard(fast.unwrap_or(false))
}

// -- 实例查询 ----------------------------------------------------------------

#[tauri::command]
pub fn list_instances(state: State<'_, AppState>) -> Result<Vec<InstanceView>, IpcError> {
    state.backend.list_instances()
}

/// 按网络名聚合，供总览左侧网络栏使用。
#[tauri::command]
pub fn list_networks(state: State<'_, AppState>) -> Result<Vec<NetworkView>, IpcError> {
    state.backend.networks()
}

/// 清掉指向已删除实例的事件（不动活实例的历史）。
#[tauri::command]
pub fn purge_events(state: State<'_, AppState>) -> Result<PurgeEventsView, IpcError> {
    state.backend.purge_events()
}

/// 写一条网络档案（备注 / 网段），返回刷新后的整张网络列表。
#[tauri::command]
pub fn upsert_network(
    state: State<'_, AppState>,
    input: UpsertNetworkInput,
) -> Result<Vec<NetworkView>, IpcError> {
    state.backend.upsert_network(input)
}

/// 全部服务器节点（对端地址簿）。
#[tauri::command]
pub fn list_servers(state: State<'_, AppState>) -> Result<Vec<ServerView>, IpcError> {
    state.backend.servers()
}

/// 新增服务器节点，返回刷新后的整张列表。
#[tauri::command]
pub fn add_server(
    state: State<'_, AppState>,
    input: AddServerInput,
) -> Result<Vec<ServerView>, IpcError> {
    state.backend.add_server(input)
}

/// 按 id 更新服务器节点，返回刷新后的整张列表。
#[tauri::command]
pub fn update_server(
    state: State<'_, AppState>,
    server_id: String,
    input: UpdateServerInput,
) -> Result<Vec<ServerView>, IpcError> {
    state.backend.update_server(&server_id, input)
}

/// 按 id 删除服务器节点，返回刷新后的整张列表。
#[tauri::command]
pub fn remove_server(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<ServerView>, IpcError> {
    state.backend.remove_server(&server_id)
}

#[tauri::command]
pub fn get_instance(state: State<'_, AppState>, instance_id: String) -> Result<InstanceView, IpcError> {
    state.backend.instance(&instance_id)
}

#[tauri::command]
pub fn preflight_instance(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<PreflightReport, IpcError> {
    state.backend.preflight(&instance_id)
}

#[tauri::command]
pub fn instance_dir_path(state: State<'_, AppState>, instance_id: String) -> Result<String, IpcError> {
    state.backend.instance_dir(&instance_id)
}

// -- 实例写操作 --------------------------------------------------------------

#[tauri::command]
pub fn create_instance(
    state: State<'_, AppState>,
    input: CreateInstanceInput,
) -> Result<InstanceView, IpcError> {
    state.backend.create_instance(input)
}

#[tauri::command]
pub fn update_instance(
    state: State<'_, AppState>,
    instance_id: String,
    patch: UpdateInstanceInput,
) -> Result<InstanceView, IpcError> {
    state.backend.update_instance(&instance_id, patch)
}

#[tauri::command]
pub fn remove_instance(state: State<'_, AppState>, instance_id: String) -> Result<(), IpcError> {
    state.backend.remove_instance(&instance_id)
}

#[tauri::command]
pub fn start_instance(state: State<'_, AppState>, instance_id: String) -> Result<InstanceView, IpcError> {
    state.backend.start_instance(&instance_id)
}

#[tauri::command]
pub fn stop_instance(state: State<'_, AppState>, instance_id: String) -> Result<InstanceView, IpcError> {
    state.backend.stop_instance(&instance_id)
}

#[tauri::command]
pub fn restart_instance(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<InstanceView, IpcError> {
    state.backend.restart_instance(&instance_id)
}

// -- 内核 -------------------------------------------------------------------

#[tauri::command]
pub fn list_kernels(state: State<'_, AppState>) -> Result<Vec<KernelView>, IpcError> {
    state.backend.list_kernels()
}

#[tauri::command]
pub fn probe_kernel(state: State<'_, AppState>, version: String) -> Result<Vec<String>, IpcError> {
    state.backend.probe_kernel(&version)
}

#[tauri::command]
pub fn import_kernel(
    state: State<'_, AppState>,
    input: ImportKernelInput,
) -> Result<KernelView, IpcError> {
    state.backend.import_kernel(input)
}

#[tauri::command]
pub fn verify_kernel(state: State<'_, AppState>, version: String) -> Result<VerifyView, IpcError> {
    state.backend.verify_kernel(&version)
}

/// 设为全局默认内核（新建实例继承）。返回刷新后的系统视图。
#[tauri::command]
pub fn set_default_kernel(state: State<'_, AppState>, version: String) -> Result<SystemView, IpcError> {
    state.backend.set_default_kernel(&version)
}

/// 卸载内核（bundled / 默认 / 被占用时拒绝），返回刷新后的内核列表。
#[tauri::command]
pub fn uninstall_kernel(state: State<'_, AppState>, version: String) -> Result<Vec<KernelView>, IpcError> {
    state.backend.uninstall_kernel(&version)
}

/// 列出远端可下载内核。
///
/// **必须是 `async` + `spawn_blocking`**：目录抓取是阻塞网络 IO，同步命令会在
/// Tauri 主线程执行；网络慢或不可达时，校验/设默认等其它命令都会一起排队，
/// 界面看起来像卡死。
#[tauri::command]
pub async fn list_remote_kernels(
    state: State<'_, AppState>,
) -> Result<Vec<RemoteKernelView>, IpcError> {
    let backend = std::sync::Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || backend.list_remote_kernels())
        .await
        .map_err(|e| IpcError::internal(format!("远端内核目录任务异常退出: {e}")))?
}

/// 内核下载进度事件：阶段 + 字节数。前端内核中心订阅后画进度条。
pub const KERNEL_PROGRESS_EVENT: &str = "bintier://kernel-progress";

/// 下载并安装内核。
///
/// **必须是 `async`**：Tauri 2 里同步命令在主线程执行，32MB 下载会把窗口
/// 和消息循环一起冻结（用户看到的就是「点下载卡住」）。异步命令由 Tauri
/// 丢到线程池，UI 保持响应，进度靠 `bintier://kernel-progress` 事件推送。
#[tauri::command]
pub async fn download_kernel(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: DownloadKernelInput,
) -> Result<KernelView, IpcError> {
    let backend = std::sync::Arc::clone(&state.backend);
    // 下载本身是阻塞 IO（curl 子进程 + 解压），放到阻塞线程池里跑。
    tauri::async_runtime::spawn_blocking(move || {
        let sink = move |p: KernelProgress| {
            // 事件要发到 webview，仍在后台线程里做，emit 本身是线程安全的。
            let _ = app.emit(KERNEL_PROGRESS_EVENT, &p);
        };
        backend.download_kernel(input, Some(&sink))
    })
    .await
    .map_err(|e| IpcError::internal(format!("下载任务异常退出: {e}")))?
}

// -- 观测 -------------------------------------------------------------------

/// 详情页一次拿全（metrics + topology + node），一次采样共用。
#[tauri::command]
pub fn instance_detail(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<InstanceDetailView, IpcError> {
    state.backend.instance_detail(&instance_id)
}

#[tauri::command]
pub fn instance_metrics(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<MetricsView, IpcError> {
    state.backend.metrics(&instance_id)
}

#[tauri::command]
pub fn instance_topology(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<TopologyView, IpcError> {
    state.backend.topology(&instance_id)
}

#[tauri::command]
pub fn instance_node(state: State<'_, AppState>, instance_id: String) -> Result<NodeView, IpcError> {
    state.backend.node(&instance_id)
}

#[tauri::command]
pub fn instance_routes(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<RoutesView, IpcError> {
    state.backend.routes(&instance_id)
}

#[tauri::command]
pub fn instance_log(
    state: State<'_, AppState>,
    instance_id: String,
    lines: Option<usize>,
) -> Result<LogTail, IpcError> {
    state.backend.log_tail(&instance_id, lines)
}

/// 退出程序。
///
/// Windows 托盘菜单在任务栏折叠区里可能很难点，顶栏给一个等价入口。
/// 走 `tray::quit_stopping_all`：先停所有运行中实例再退，与托盘「退出」同一条路。
#[tauri::command]
pub fn quit_app(app: tauri::AppHandle) {
    crate::logging::log("INFO", "用户退出程序（托盘/顶栏）");
    crate::tray::quit_stopping_all(&app);
}

/// 关窗询问框选「最小化到托盘」：只藏窗口，实例照跑。
#[tauri::command]
pub fn hide_main_window(app: tauri::AppHandle) {
    crate::tray::hide_to_tray(&app);
}

/// 关窗询问框选「退出并关闭所有实例」：优雅停完实例再退出。
#[tauri::command]
pub fn quit_and_stop_all(app: tauri::AppHandle) {
    crate::tray::quit_stopping_all(&app);
}

/// 以管理员身份重启 BinTier（UAC）。TUN 组网必须提权，这是给 E5001 的逃生口。
///
/// 成功后本进程自行退出，把位置让给新的提升实例——Job Object 会收走
/// 未分离的内核，避免双开抢端口。
#[tauri::command]
pub fn restart_elevated(app: tauri::AppHandle) -> Result<(), IpcError> {
    crate::logging::log("INFO", "请求以管理员身份重启");
    // 带上自己的 PID：新进程要先等我们退出才能拿单实例锁（见 main.rs）。
    let marker = format!("{}{}", crate::TAKEOVER_PID_ARG, std::process::id());
    bin_platform::relaunch_elevated_with_args(&[marker.as_str()]).map_err(|e| {
        IpcError::fault(bin_state::FaultCode::PermissionRequired).with_detail(e.to_string())
    })?;
    // 用 Tauri 退出而不是 process::exit：后者不关窗口，任务栏会留幽灵条目。
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        // 托盘会拦 CloseRequested，退出前必须先表明意图。
        if let Some(f) = app.try_state::<crate::tray::QuitFlag>() {
            f.set();
        }
        app.exit(0);
    });
    Ok(())
}
// -- 可达性探测 --------------------------------------------------------------

/// 探测目标：id 只用于回传对应关系，前端拿它匹配列表项。
#[derive(serde::Deserialize)]
pub struct ProbeTarget {
    pub id: String,
    pub host: String,
    pub port: u16,
}

#[derive(serde::Serialize)]
pub struct ProbeOutcome {
    pub id: String,
    pub ok: bool,
    pub latency_ms: u32,
}

/// 批量 TCP 建连探测（并发）。
///
/// 只做三次握手，不发应用层数据，所以对 SSH/RDP 这类协议也没有副作用。
/// 超时压到 1.5s：地址簿是给人看的，宁可标「不可达」也不要让界面等太久。
#[tauri::command]
pub fn probe_endpoints(targets: Vec<ProbeTarget>) -> Vec<ProbeOutcome> {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::{Duration, Instant};

    std::thread::scope(|scope| {
        let handles: Vec<_> = targets
            .into_iter()
            .map(|t| {
                scope.spawn(move || {
                    let started = Instant::now();
                    let ok = (t.host.as_str(), t.port)
                        .to_socket_addrs()
                        .ok()
                        .and_then(|mut it| it.next())
                        .map(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(1500)).is_ok())
                        .unwrap_or(false);
                    ProbeOutcome {
                        id: t.id,
                        ok,
                        latency_ms: if ok { started.elapsed().as_millis() as u32 } else { 0 },
                    }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

#[cfg(test)]
mod remote_view_tests {
    use super::{normalize_remote_fps_cap, parse_ipv4, with_viewer_prefs, RemoteLanScope};

    #[test]
    fn viewer_prefs_append_to_fragment() {
        let url = tauri::Url::parse("http://192.168.1.20:7444/t/ABC123").unwrap();
        let target = with_viewer_prefs(url, 90, true);
        assert_eq!(
            target.as_str(),
            "http://192.168.1.20:7444/t/ABC123#bt-fps=90&bt-saver=1"
        );
    }

    #[test]
    fn viewer_prefs_default_auto_mode() {
        let url = tauri::Url::parse("https://desk.example:7443/").unwrap();
        let target = with_viewer_prefs(url, 0, false);
        assert_eq!(target.fragment(), Some("bt-fps=0&bt-saver=0"));
    }

    #[test]
    fn fps_cap_only_accepts_supported_values() {
        assert_eq!(normalize_remote_fps_cap(None).unwrap(), 0);
        assert_eq!(normalize_remote_fps_cap(Some(60)).unwrap(), 60);
        assert_eq!(normalize_remote_fps_cap(Some(120)).unwrap(), 120);
        assert!(normalize_remote_fps_cap(Some(30)).is_err());
        assert!(normalize_remote_fps_cap(Some(144)).is_err());
    }

    #[test]
    fn ipv4_parser_rejects_bad_octets_and_leading_zeros() {
        assert_eq!(parse_ipv4("10.126.126.2"), Some(0x0A7E7E02));
        assert_eq!(parse_ipv4("0.0.0.0"), Some(0));
        assert_eq!(parse_ipv4("256.1.1.1"), None);
        assert_eq!(parse_ipv4("10.126.126"), None);
        assert_eq!(parse_ipv4("010.0.0.1"), None);
        assert_eq!(parse_ipv4("fe80::1"), None);
    }

    #[test]
    fn lan_scope_only_allows_devices_in_the_connected_easy_tier_lan() {
        let scope = RemoteLanScope::parse("10.126.126.2/24")
            .unwrap()
            .with_hosts(
                vec!["MyPC".to_string(), "macbook".to_string()],
                vec!["10.126.126.9".to_string()],
            );
        assert!(scope.allows("10.126.126.5"));
        assert!(scope.allows("10.126.126.2"));
        assert!(scope.allows("mypc"));
        assert!(scope.allows("MACBOOK."));
        assert!(!scope.allows("192.168.1.20"));
        assert!(!scope.allows("10.126.127.5"));
        assert!(!scope.allows("8.8.8.8"));
        assert!(!scope.allows("other-host"));
        assert!(!scope.allows("fe80::1"));
    }

    #[test]
    fn lan_scope_allows_listed_peer_outside_the_subnet_mask() {
        let scope = RemoteLanScope::parse("10.126.126.2/24")
            .unwrap()
            .with_hosts(Vec::<String>::new(), vec!["192.168.1.50".to_string()]);
        assert!(scope.allows("192.168.1.50"));
        assert!(!scope.allows("192.168.1.51"));
    }

    #[test]
    fn lan_scope_rejects_missing_or_unbounded_prefix() {
        assert!(RemoteLanScope::parse("10.126.126.2").is_none());
        assert!(RemoteLanScope::parse("10.126.126.2/0").is_none());
        assert!(RemoteLanScope::parse("10.126.126.2/33").is_none());
        assert!(RemoteLanScope::parse("not-a-cidr/24").is_none());
    }
}
