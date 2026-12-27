// 远程桌面地址解析。
//
// BinTier 不内置 TailRemote 的代码，只在独立 WebView2 窗口里加载对方的浏览器
// 查看器。这里负责把「设备地址 / 分享链接 / 访问口令」整理成最终 URL，并挡掉
// 非 http(s) 的协议——真正的窗口与导航限制在桌面壳里还会再做一遍。

export interface RemoteDesktopTarget {
  url: string;
  host: string;
  port: number;
  token?: string;
}

export type RemoteDesktopParseResult =
  | { ok: true; target: RemoteDesktopTarget }
  | { ok: false; error: string };

/** 查看器帧率上限：0 表示自动（由查看器按两端刷新率协商，最高 120 fps）。 */
export type RemoteFpsCap = 0 | 60 | 90 | 120;

export interface RemoteViewerPrefs {
  fpsCap: RemoteFpsCap;
  /** 省流模式：固定 30 fps，并把码率限制在约 3 Mbps。 */
  dataSaver: boolean;
}

export const REMOTE_VIEWER_PREFS_KEY = 'bintier.remote.viewerPrefs';
export const REMOTE_FPS_CAPS: readonly RemoteFpsCap[] = [0, 60, 90, 120];
export const DEFAULT_REMOTE_VIEWER_PREFS: RemoteViewerPrefs = { fpsCap: 0, dataSaver: false };

export function normalizeRemoteViewerPrefs(raw: unknown): RemoteViewerPrefs {
  if (!raw || typeof raw !== 'object') return { ...DEFAULT_REMOTE_VIEWER_PREFS };
  const input = raw as { fpsCap?: unknown; dataSaver?: unknown };
  const fpsCap =
    typeof input.fpsCap === 'number' && (REMOTE_FPS_CAPS as readonly number[]).includes(input.fpsCap)
      ? (input.fpsCap as RemoteFpsCap)
      : 0;
  return { fpsCap, dataSaver: input.dataSaver === true };
}

export function loadRemoteViewerPrefs(): RemoteViewerPrefs {
  if (typeof window === 'undefined') return { ...DEFAULT_REMOTE_VIEWER_PREFS };
  try {
    const raw = localStorage.getItem(REMOTE_VIEWER_PREFS_KEY);
    return normalizeRemoteViewerPrefs(raw ? JSON.parse(raw) : null);
  } catch {
    return { ...DEFAULT_REMOTE_VIEWER_PREFS };
  }
}

export function saveRemoteViewerPrefs(prefs: RemoteViewerPrefs): void {
  if (typeof window === 'undefined') return;
  try {
    localStorage.setItem(REMOTE_VIEWER_PREFS_KEY, JSON.stringify(normalizeRemoteViewerPrefs(prefs)));
  } catch {
    // 本地存储不可用时保持内存态即可，不影响本次连接。
  }
}

const EXPLICIT_SCHEME = /^[a-z][a-z0-9+.-]*:\/\//i;
const BLOCKED_BARE_SCHEME = /^(javascript|data|file|blob|about|ftp|mailto|tel|ws|wss):/i;
const HTTP_COLON_ONLY = /^https?:/i;
const WINDOWS_DRIVE = /^[a-z]:[\\/]/i;
const SHORT_TOKEN = /^[a-z0-9]{6}$/i;
const TOKEN_CHARS = /^[a-z0-9._~-]+$/i;

const DEFAULT_HTTP_PORT = 7444;
const DEFAULT_HTTPS_PORT = 7443;

// -- EasyTier 虚拟局域网限制 --------------------------------------------------

/** 未连接 EasyTier 网络时打开/提交远程桌面给用户的提示。 */
export const REMOTE_DESKTOP_NEEDS_LAN = '请先连接 EasyTier 网络，再使用远程桌面';
/** 目标不在当前 EasyTier 虚拟局域网内时的提示。 */
export const REMOTE_DESKTOP_OUTSIDE_LAN = '只能连接当前 EasyTier 网络内的设备';

/** 当前已连接 EasyTier 实例的虚拟局域网范围。 */
export interface RemoteLanScope {
  /** 本机虚拟 IPv4，例如 `10.126.126.2`。 */
  localIp: string;
  /** 虚拟网段的网络地址（无符号 32 位）。 */
  network: number;
  /** 子网掩码（无符号 32 位）。 */
  mask: number;
  /** 可读网段，例如 `10.126.126.0/24`。 */
  cidr: string;
  /** 当前网络里已发现的主机名（小写）。 */
  hostnames: string[];
  /** 当前网络里已发现的设备 IPv4。 */
  peers: string[];
}

/** 由当前运行实例的 `ipv4_cidr` 与拓扑节点构造范围所需的原始信息。 */
export interface RemoteLanSource {
  cidr?: string | null;
  hostnames?: ReadonlyArray<string | null | undefined>;
  ips?: ReadonlyArray<string | null | undefined>;
}

export function parseIpv4(text: string): number | null {
  const parts = text.trim().split('.');
  if (parts.length !== 4) return null;
  let value = 0;
  for (const part of parts) {
    // 拒绝空段、前导零（010）和超过 3 位的写法，避免与八进制解析产生歧义。
    if (!/^(0|[1-9]\d{0,2})$/.test(part)) return null;
    const octet = Number(part);
    if (octet > 255) return null;
    value = ((value << 8) | octet) >>> 0;
  }
  return value;
}

function formatIpv4(value: number): string {
  return [24, 16, 8, 0].map((shift) => (value >>> shift) & 0xff).join('.');
}

function normalizeHost(host: string): string {
  return host.trim().replace(/\.$/, '').toLowerCase();
}

/** 当前运行实例的 EasyTier 虚拟局域网；未连接、地址缺失或前缀非法时返回 null。 */
export function buildRemoteLanScope(
  source: RemoteLanSource | null | undefined,
): RemoteLanScope | null {
  if (!source) return null;
  const raw = source.cidr?.trim() ?? '';
  const slash = raw.lastIndexOf('/');
  if (slash <= 0 || slash === raw.length - 1) return null;
  const address = parseIpv4(raw.slice(0, slash));
  const prefix = Number(raw.slice(slash + 1));
  if (address === null || !Number.isInteger(prefix) || prefix < 1 || prefix > 32) return null;
  const mask = prefix === 32 ? 0xffffffff : ((0xffffffff << (32 - prefix)) >>> 0);
  const network = (address & mask) >>> 0;
  const hostnames = (source.hostnames ?? [])
    .map((value) => (typeof value === 'string' ? normalizeHost(value) : ''))
    .filter((value) => value.length > 0);
  const peers = (source.ips ?? [])
    .map((value) => (typeof value === 'string' ? parseIpv4(value) : null))
    .filter((value): value is number => value !== null)
    .map(formatIpv4);
  return {
    localIp: formatIpv4(address),
    network,
    mask,
    cidr: `${formatIpv4(network)}/${prefix}`,
    hostnames,
    peers,
  };
}

/** 校验远程桌面目标是否属于当前 EasyTier 虚拟局域网；允许时返回 null。 */
export function remoteDesktopTargetError(
  host: string,
  scope: RemoteLanScope | null,
): string | null {
  if (!scope) return REMOTE_DESKTOP_NEEDS_LAN;
  const normalized = normalizeHost(host);
  const ip = parseIpv4(normalized);
  if (ip !== null) {
    if (((ip & scope.mask) >>> 0) === scope.network) return null;
    if (scope.peers.includes(formatIpv4(ip))) return null;
    return REMOTE_DESKTOP_OUTSIDE_LAN;
  }
  // EasyTier 虚拟局域网是 IPv4；IPv6 字面量和陌生域名都不算同一局域网。
  if (normalized && !normalized.includes(':') && scope.hostnames.includes(normalized)) return null;
  return REMOTE_DESKTOP_OUTSIDE_LAN;
}

/**
 * 把本机共享的直连链接换到当前 EasyTier 虚拟地址上。
 *
 * TailRemote 自己选的通常是局域网地址；同一 EasyTier 网络里的设备只能访问虚拟地址。
 * 仅处理 HTTP 直连链接（HTTPS 是 Tailscale 域名，不能直接替换主机名）。
 */
export function buildEasyTierHostShare(
  link: string | null | undefined,
  scope: RemoteLanScope | null,
): { address: string; link: string } | null {
  if (!link || !scope) return null;
  let url: URL;
  try {
    url = new URL(link);
  } catch {
    return null;
  }
  if (url.protocol !== 'http:') return null;
  url.hostname = scope.localIp;
  const full = url.toString();
  const base = new URL(full);
  base.pathname = '/';
  base.search = '';
  base.hash = '';
  return { address: base.toString().replace(/\/$/, ''), link: full };
}

function originPort(scheme: string): number {
  return scheme === 'https' ? DEFAULT_HTTPS_PORT : DEFAULT_HTTP_PORT;
}

/** 判断用户输入里是否显式写了端口（`host:80` 会被 URL 归一化掉，必须提前看原文）。 */
function hasExplicitPort(raw: string): boolean {
  const authority = raw.slice(raw.indexOf('//') + 2).split(/[/?#]/, 1)[0] ?? '';
  const hostPort = authority.slice(authority.lastIndexOf('@') + 1);
  if (hostPort.startsWith('[')) return /^\[[^\]]+\]:\d+$/.test(hostPort);
  return /:\d+$/.test(hostPort);
}

function readToken(url: URL): string | undefined {
  const pathMatch = /^\/t\/([^/]+)\/?$/i.exec(url.pathname);
  if (pathMatch) {
    try {
      return decodeURIComponent(pathMatch[1]);
    } catch {
      return pathMatch[1];
    }
  }
  const queryToken = url.searchParams.get('token');
  return queryToken ? queryToken : undefined;
}

function applyToken(url: URL, token: string): void {
  const pathMatch = /^\/t\/[^/]+\/?$/i.test(url.pathname);
  if (pathMatch) {
    url.pathname = `/t/${encodeURIComponent(token)}`;
    url.searchParams.delete('token');
    return;
  }
  const rooted = url.pathname === '' || url.pathname === '/';
  if (rooted && SHORT_TOKEN.test(token)) {
    url.pathname = `/t/${encodeURIComponent(token)}`;
    url.searchParams.delete('token');
    return;
  }
  // 长口令或带其它路径（如 /display/<id>）时用查询参数，避免破坏原路径。
  url.searchParams.set('token', token);
}

export function buildRemoteDesktopTarget(
  input: string,
  token?: string,
): RemoteDesktopParseResult {
  const raw = input.trim();
  if (!raw) {
    return { ok: false, error: '请输入对方的 IP、主机名或分享链接' };
  }

  let candidate: string;
  if (EXPLICIT_SCHEME.test(raw)) {
    const scheme = raw.slice(0, raw.indexOf(':')).toLowerCase();
    if (scheme !== 'http' && scheme !== 'https') {
      return { ok: false, error: '只支持 http:// 或 https:// 地址' };
    }
    candidate = raw;
  } else if (BLOCKED_BARE_SCHEME.test(raw) || WINDOWS_DRIVE.test(raw) || HTTP_COLON_ONLY.test(raw)) {
    return { ok: false, error: '地址格式不正确，请填写 IP、主机名或完整分享链接' };
  } else {
    candidate = `http://${raw}`;
  }

  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    return { ok: false, error: '地址格式不正确，请检查主机名和端口' };
  }

  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    return { ok: false, error: '只支持 http:// 或 https:// 地址' };
  }
  if (!parsed.hostname) {
    return { ok: false, error: '地址里缺少主机名或 IP' };
  }
  if (parsed.username || parsed.password) {
    return { ok: false, error: '地址里不要包含用户名或密码' };
  }
  if (parsed.port === '0') {
    return { ok: false, error: '端口号无效（应为 1–65535）' };
  }

  const scheme = parsed.protocol.slice(0, -1);
  if (!hasExplicitPort(candidate)) {
    parsed.port = String(originPort(scheme));
  }

  const typedToken = token?.trim() ?? '';
  if (typedToken) {
    if (!TOKEN_CHARS.test(typedToken)) {
      return { ok: false, error: '访问口令只能包含字母、数字和 - _ . ~' };
    }
    applyToken(parsed, typedToken);
  }

  const finalToken = readToken(parsed);
  const port = Number(parsed.port || originPort(scheme));

  return {
    ok: true,
    target: {
      url: parsed.toString(),
      host: parsed.hostname,
      port,
      token: finalToken,
    },
  };
}
