import { useEffect, useId, useRef, useState } from 'react';

import { api, errorText, isTauri } from '../api';
import { copyText } from '../lib/clipboard';
import { useFocusTrap } from '../lib/focus';
import type { RemoteHostView } from '../types';
import { CloseGlyph } from './icons';
import {
  buildEasyTierHostShare,
  buildRemoteDesktopTarget,
  loadRemoteViewerPrefs,
  REMOTE_DESKTOP_NEEDS_LAN,
  remoteDesktopTargetError,
  saveRemoteViewerPrefs,
  type RemoteFpsCap,
  type RemoteLanScope,
  type RemoteViewerPrefs,
} from './remoteDesktop';

export interface FieldRemoteDesktopProps {
  open: boolean;
  initial: { host?: string; name?: string } | null;
  /** 当前网络是否已连接 EasyTier（用于区分「未连接」与「正在读取虚拟网段」）。 */
  connected: boolean;
  /** 当前已连接 EasyTier 网络的虚拟局域网；未连接或地址未就绪时为 null。 */
  lan: RemoteLanScope | null;
  onClose: () => void;
  onNotify: (message: string, tone?: 'info' | 'success' | 'warning' | 'error') => void;
}

export function FieldRemoteDesktop({
  open,
  initial,
  connected,
  lan,
  onClose,
  onNotify,
}: FieldRemoteDesktopProps) {
  const [input, setInput] = useState('');
  const [token, setToken] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [host, setHost] = useState<RemoteHostView | null>(null);
  const [hostBusy, setHostBusy] = useState(false);
  const [hostLoading, setHostLoading] = useState(false);
  const [hostError, setHostError] = useState<string | null>(null);
  const [prefs, setPrefs] = useState<RemoteViewerPrefs>(() => loadRemoteViewerPrefs());
  const panelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const titleId = useId();
  useFocusTrap(panelRef, open, { onEscape: onClose, initialFocusRef: inputRef });

  useEffect(() => {
    if (!open) return;
    setInput(initial?.host ?? '');
    setToken('');
    setError(null);
    setBusy(false);
    setHostError(null);
    if (!isTauri()) {
      setHost(null);
      setHostLoading(false);
      return;
    }
    let alive = true;
    setHostLoading(true);
    void api
      .remoteHostStatus()
      .then((next) => {
        if (alive) setHost(next);
      })
      .catch((nextError) => {
        if (alive) setHostError(errorText(nextError));
      })
      .finally(() => {
        if (alive) setHostLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [open, initial?.host, initial?.name]);

  if (!open) return null;

  const activeLan = connected ? lan : null;
  const lanReady = activeLan !== null;

  const updatePrefs = (patch: Partial<RemoteViewerPrefs>) => {
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      saveRemoteViewerPrefs(next);
      return next;
    });
  };

  const submit = async () => {
    if (busy) return;
    const parsed = buildRemoteDesktopTarget(input, token);
    if (!parsed.ok) {
      setError(parsed.error);
      return;
    }
    const lanError = remoteDesktopTargetError(parsed.target.host, activeLan);
    if (lanError) {
      setError(lanError);
      return;
    }
    if (!isTauri()) {
      setError('浏览器演示模式不会打开远程桌面窗口，请使用 BinTier 桌面端。');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.openRemoteDesktop(parsed.target.url, {
        fpsCap: prefs.fpsCap,
        dataSaver: prefs.dataSaver,
      });
      onNotify('已在 BinTier 中打开远程桌面', 'success');
      onClose();
    } catch (nextError) {
      setError(errorText(nextError));
    } finally {
      setBusy(false);
    }
  };

  const title =
    initial?.name !== undefined && initial.name !== ''
      ? `连接 ${initial.name} 的桌面`
      : '远程桌面';

  const copyHostValue = async (value: string | null, label: string) => {
    if (!value) return;
    const ok = await copyText(value);
    onNotify(ok ? `${label}已复制` : '复制失败，请手动选择', ok ? 'success' : 'error');
  };

  const startHost = async () => {
    if (hostBusy) return;
    if (!activeLan) {
      setHostError(connected ? '正在读取 EasyTier 虚拟网段，请稍后重试' : REMOTE_DESKTOP_NEEDS_LAN);
      return;
    }
    setHostBusy(true);
    setHostError(null);
    try {
      const next = await api.remoteHostStart();
      setHost(next);
      if (next.running) onNotify('已开启本机远程桌面共享', 'success');
      if (next.warning) onNotify(next.warning, 'warning');
    } catch (nextError) {
      setHostError(errorText(nextError));
    } finally {
      setHostBusy(false);
    }
  };

  const stopHost = async () => {
    if (hostBusy) return;
    setHostBusy(true);
    setHostError(null);
    try {
      const next = await api.remoteHostStop();
      setHost(next);
      onNotify('已关闭本机远程桌面共享', 'info');
    } catch (nextError) {
      setHostError(errorText(nextError));
    } finally {
      setHostBusy(false);
    }
  };

  const lanShare = host?.running ? buildEasyTierHostShare(host.link, activeLan) : null;
  const shareAddress = lanShare?.address ?? host?.address ?? null;
  const shareLink = lanShare?.link ?? host?.link ?? null;
  const shareNote =
    lanShare && activeLan
      ? `已改用 EasyTier 虚拟地址，只有当前网络（${activeLan.cidr}）内的设备能连接这台电脑。退出 BinTier 时会自动停止共享。`
      : '同一 EasyTier 网络内的朋友，在「远程桌面」里粘贴完整链接，或填写地址和口令即可连接。退出 BinTier 时会自动停止共享。';

  return (
    <>
      <div
        className="f3-modal-scrim is-open"
        aria-hidden="true"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) onClose();
        }}
      />
      <div
        ref={panelRef}
        className="f3-modal is-open"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
      >
        <header className="f3-modal__head">
          <div>
            <h2 className="f3-modal__title" id={titleId}>
              {title}
            </h2>
            <p className="f3-modal__sub">连接对方的桌面，或让同一网络里的朋友连接这台电脑。</p>
          </div>
          <button
            type="button"
            className="f3-icon-close"
            aria-label="关闭"
            onClick={onClose}
          >
            <CloseGlyph />
          </button>
        </header>

        <section className="f3-remote-block">
          <h3 className="f3-remote-block__title">连接别人的桌面</h3>
          <div
            className={lanReady ? 'f3-info-note' : 'f3-warning-note'}
            role="status"
            data-testid="remote-lan-status"
          >
            {lanReady
              ? `仅可连接当前 EasyTier 网络（${activeLan.cidr}）内的设备。`
              : connected
                ? '正在获取 EasyTier 虚拟网段，请稍后重试。'
                : '未连接 EasyTier 网络，远程桌面不可用。请先在首页连接 EasyTier 网络。'}
          </div>
          <form
            className="f3-remote-form"
            onSubmit={(event) => {
              event.preventDefault();
              void submit();
            }}
          >
            <label className="f3-remote-field">
              <span>分享链接或设备地址</span>
              <input
                ref={inputRef}
                type="text"
                className="f3-text-input f3-remote-input"
                value={input}
                onChange={(event) => setInput(event.target.value)}
                placeholder={
                  activeLan
                    ? `${activeLan.localIp} 或 http://${activeLan.localIp}:7444/t/ABC123`
                    : '先连接 EasyTier 网络'
                }
                autoComplete="off"
                autoCapitalize="off"
                spellCheck={false}
              />
            </label>

            <label className="f3-remote-field">
              <span>访问口令（可选）</span>
              <input
                type="text"
                className="f3-text-input f3-remote-input f3-mono"
                value={token}
                onChange={(event) => setToken(event.target.value)}
                placeholder="分享链接里已带口令时可留空"
                autoComplete="off"
                autoCapitalize="off"
                spellCheck={false}
              />
            </label>

            <div className="f3-remote-quality">
              <label className="f3-remote-quality__row">
                <span>帧率上限</span>
                <select
                  className="f3-text-input f3-remote-select"
                  value={prefs.dataSaver ? 'saver' : String(prefs.fpsCap)}
                  disabled={prefs.dataSaver}
                  onChange={(event) => {
                    const value = Number(event.target.value);
                    const fpsCap: RemoteFpsCap =
                      value === 60 || value === 90 || value === 120 ? value : 0;
                    updatePrefs({ fpsCap });
                  }}
                >
                  {prefs.dataSaver ? <option value="saver">30 fps（省流）</option> : null}
                  <option value="0">自动（最高 120 fps）</option>
                  <option value="60">60 fps</option>
                  <option value="90">90 fps</option>
                  <option value="120">120 fps</option>
                </select>
              </label>
              <label className="f3-remote-quality__row">
                <span>省流模式</span>
                <input
                  type="checkbox"
                  className="f3-switch"
                  checked={prefs.dataSaver}
                  onChange={(event) => updatePrefs({ dataSaver: event.target.checked })}
                />
              </label>
            </div>
            <div className="f3-remote-quality__hint">
              最高 120 fps，实际帧率还受对方显示器刷新率与网络影响；省流模式固定 30 fps，并把码率限制在约 3 Mbps。
            </div>

            <div className="f3-info-note">
              对方也使用 BinTier，并在「远程桌面」里开启本机共享后，填写这里显示的地址和口令即可连接；只能连接当前 EasyTier 网络内的设备。口令不会保存。
            </div>

            {error ? (
              <div className="f3-modal__error" role="alert">
                {error}
              </div>
            ) : null}

            <footer className="f3-modal__foot">
              <button type="button" className="f3-ghost" onClick={onClose}>
                取消
              </button>
              <button type="submit" className="f3-primary" disabled={busy || !lanReady}>
                {busy ? '正在打开…' : '连接'}
              </button>
            </footer>
          </form>
        </section>

        <div className="f3-remote-divider" />

        <section className="f3-remote-block">
          <h3 className="f3-remote-block__title">让别人连接这台电脑</h3>
          {!lanReady ? (
            <div className="f3-warning-note" role="status">
              {connected
                ? '正在获取 EasyTier 虚拟网段，请稍后重试。'
                : '未连接 EasyTier 网络，远程桌面不可用。请在首页连接网络后再开启本机共享。'}
            </div>
          ) : null}
          {!isTauri() ? (
            <div className="f3-info-note">
              浏览器演示模式不会真正开启本机共享，请使用 BinTier 桌面端。
            </div>
          ) : hostLoading ? (
            <p className="f3-remote-block__hint">正在读取本机共享状态…</p>
          ) : host?.running ? (
            <>
              <div className="f3-remote-share">
                <div className="f3-remote-share__row">
                  <span>连接地址</span>
                  <code>{shareAddress ?? shareLink ?? '—'}</code>
                  <button
                    type="button"
                    className="f3-secondary"
                    disabled={!shareAddress}
                    onClick={() => void copyHostValue(shareAddress, '连接地址')}
                  >
                    复制
                  </button>
                </div>
                <div className="f3-remote-share__row">
                  <span>访问口令</span>
                  <code>{host.code ?? '—'}</code>
                  <button
                    type="button"
                    className="f3-secondary"
                    disabled={!host.code}
                    onClick={() => void copyHostValue(host.code, '访问口令')}
                  >
                    复制
                  </button>
                </div>
                {host.warning ? <div className="f3-warning-note">{host.warning}</div> : null}
                <div className="f3-remote-share__actions">
                  <button
                    type="button"
                    className="f3-secondary"
                    disabled={!shareLink}
                    onClick={() => void copyHostValue(shareLink, '完整链接')}
                  >
                    复制完整链接
                  </button>
                  <button
                    type="button"
                    className="f3-ghost f3-danger"
                    disabled={hostBusy}
                    onClick={() => void stopHost()}
                  >
                    {hostBusy ? '正在关闭…' : '关闭共享'}
                  </button>
                </div>
              </div>
              <div className="f3-info-note">{shareNote}</div>
            </>
          ) : (
            <>
              <p className="f3-remote-block__hint">
                开启后，别人可以在 BinTier 里输入这里显示的地址和口令来操作这台电脑。
              </p>
              <button
                type="button"
                className="f3-primary f3-remote-share-start"
                disabled={hostBusy || !lanReady}
                onClick={() => void startHost()}
              >
                {hostBusy ? '正在开启…' : '开启本机共享'}
              </button>
              <div className="f3-info-note">
                首次开启时 BinTier 会请求一次管理员授权来放行防火墙；之后再次开启不会重复询问。
              </div>
            </>
          )}
          {hostError ? (
            <div className="f3-modal__error" role="alert">
              {hostError}
            </div>
          ) : null}
        </section>
      </div>
    </>
  );
}
