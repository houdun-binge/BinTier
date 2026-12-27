import { describe, expect, it } from 'vitest';

import {
  buildEasyTierHostShare,
  buildRemoteLanScope,
  buildRemoteDesktopTarget,
  loadRemoteViewerPrefs,
  normalizeRemoteViewerPrefs,
  REMOTE_DESKTOP_NEEDS_LAN,
  REMOTE_DESKTOP_OUTSIDE_LAN,
  remoteDesktopTargetError,
} from './remoteDesktop';

function parse(input: string, token?: string) {
  const result = buildRemoteDesktopTarget(input, token);
  if (!result.ok) throw new Error(result.error);
  return result.target;
}

describe('远程桌面地址解析', () => {
  it('只有 IP 时补 http 和默认 Direct 端口 7444', () => {
    expect(parse('192.168.1.20')).toMatchObject({
      url: 'http://192.168.1.20:7444/',
      host: '192.168.1.20',
      port: 7444,
      token: undefined,
    });
  });

  it('IP 带端口时保留用户端口', () => {
    expect(parse('192.168.1.20:17444').url).toBe('http://192.168.1.20:17444/');
  });

  it('解析 /t/ 短口令分享链接', () => {
    expect(parse('http://192.168.1.20:7444/t/A3K9M7')).toMatchObject({
      url: 'http://192.168.1.20:7444/t/A3K9M7',
      token: 'A3K9M7',
    });
  });

  it('解析 ?token= 长口令分享链接', () => {
    const token = '0123456789abcdef0123456789abcdef';
    expect(parse(`http://192.168.1.20:7444/?token=${token}`)).toMatchObject({
      url: `http://192.168.1.20:7444/?token=${token}`,
      token,
    });
  });

  it('https 缺省端口用 7443', () => {
    expect(parse('https://machine.ts.net')).toMatchObject({
      url: 'https://machine.ts.net:7443/',
      port: 7443,
    });
  });

  it('手动填短口令时生成 /t/ 路径', () => {
    expect(parse('192.168.1.20', 'A3K9M7')).toMatchObject({
      url: 'http://192.168.1.20:7444/t/A3K9M7',
      token: 'A3K9M7',
    });
  });

  it('手动填长口令时放到查询参数', () => {
    const token = '0123456789abcdef0123456789abcdef';
    expect(parse('https://machine.ts.net:7443', token).url).toBe(
      `https://machine.ts.net:7443/?token=${token}`,
    );
  });

  it('保留 /display/ 路径并用查询参数携带口令', () => {
    expect(parse('http://192.168.1.20:7444/display/living-room', 'A3K9M7').url).toBe(
      'http://192.168.1.20:7444/display/living-room?token=A3K9M7',
    );
  });

  it('显式 80 端口不会被默认 7444 覆盖', () => {
    expect(parse('http://192.168.1.20:80').url).toBe('http://192.168.1.20/');
  });

  it('空输入给出中文错误', () => {
    const result = buildRemoteDesktopTarget('   ');
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error).toContain('请输入');
  });

  it('拒绝非 http(s) 协议', () => {
    for (const input of ['javascript:alert(1)', 'file:///C:/Windows/win.ini', 'ftp://host/x']) {
      const result = buildRemoteDesktopTarget(input);
      expect(result.ok).toBe(false);
    }
  });

  it('拒绝带用户名密码的地址', () => {
    const result = buildRemoteDesktopTarget('http://user:pass@192.168.1.20:7444');
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error).toContain('用户名或密码');
  });

  it('拒绝非法端口', () => {
    expect(buildRemoteDesktopTarget('http://192.168.1.20:99999').ok).toBe(false);
  });
});

describe('远程桌面画面偏好', () => {
  it('缺省为自动帧率且不省流', () => {
    expect(normalizeRemoteViewerPrefs(null)).toEqual({ fpsCap: 0, dataSaver: false });
    expect(normalizeRemoteViewerPrefs(undefined)).toEqual({ fpsCap: 0, dataSaver: false });
  });

  it('保留合法的帧率上限与省流开关', () => {
    expect(normalizeRemoteViewerPrefs({ fpsCap: 60, dataSaver: true })).toEqual({
      fpsCap: 60,
      dataSaver: true,
    });
    expect(normalizeRemoteViewerPrefs({ fpsCap: 120, dataSaver: false })).toEqual({
      fpsCap: 120,
      dataSaver: false,
    });
  });

  it('非法帧率回落到自动，非布尔省流按关闭处理', () => {
    expect(normalizeRemoteViewerPrefs({ fpsCap: 45, dataSaver: 'yes' })).toEqual({
      fpsCap: 0,
      dataSaver: false,
    });
  });

  it('没有本地存储时读取默认值', () => {
    expect(loadRemoteViewerPrefs()).toEqual({ fpsCap: 0, dataSaver: false });
  });
});

describe('EasyTier 虚拟局域网限制', () => {
  const scope = buildRemoteLanScope({
    cidr: '10.126.126.2/24',
    hostnames: ['MyPC', 'macbook', null],
    ips: ['10.126.126.9', undefined],
  });

  it('由本机 ipv4_cidr 与拓扑节点构造范围', () => {
    expect(scope).not.toBeNull();
    expect(scope?.localIp).toBe('10.126.126.2');
    expect(scope?.cidr).toBe('10.126.126.0/24');
    expect(scope?.hostnames).toEqual(['mypc', 'macbook']);
    expect(scope?.peers).toEqual(['10.126.126.9']);
  });

  it('允许连接同一虚拟网段内的 IP 与拓扑里出现的主机名', () => {
    expect(remoteDesktopTargetError('10.126.126.5', scope)).toBeNull();
    expect(remoteDesktopTargetError('10.126.126.2', scope)).toBeNull();
    expect(remoteDesktopTargetError('10.126.126.9', scope)).toBeNull();
    expect(remoteDesktopTargetError('mypc', scope)).toBeNull();
    expect(remoteDesktopTargetError('MACBOOK', scope)).toBeNull();
  });

  it('拒绝公网、其它网段、陌生域名与 IPv6', () => {
    for (const host of ['192.168.1.20', '10.126.127.5', '8.8.8.8', 'evil.example', 'fe80::1']) {
      expect(remoteDesktopTargetError(host, scope)).toBe(REMOTE_DESKTOP_OUTSIDE_LAN);
    }
  });

  it('未连接时拒绝任何目标', () => {
    expect(remoteDesktopTargetError('10.126.126.5', null)).toBe(REMOTE_DESKTOP_NEEDS_LAN);
  });

  it('前缀缺失或非法时不构造范围', () => {
    expect(buildRemoteLanScope(null)).toBeNull();
    expect(buildRemoteLanScope({ cidr: '10.126.126.2' })).toBeNull();
    expect(buildRemoteLanScope({ cidr: '10.126.126.2/0' })).toBeNull();
    expect(buildRemoteLanScope({ cidr: '10.126.126.2/33' })).toBeNull();
  });

  it('本机共享直连链接换到 EasyTier 虚拟地址', () => {
    expect(buildEasyTierHostShare('http://192.168.1.20:7444/t/ABC123', scope)).toEqual({
      address: 'http://10.126.126.2:7444',
      link: 'http://10.126.126.2:7444/t/ABC123',
    });
    expect(buildEasyTierHostShare('https://desk.ts.net/', scope)).toBeNull();
    expect(buildEasyTierHostShare(null, scope)).toBeNull();
  });
});
