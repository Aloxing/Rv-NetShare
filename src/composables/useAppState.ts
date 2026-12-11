import { reactive, readonly } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { AccessRecord, FastPeer, FastReceivedFile, FastSentRecord, InitialState, PathCheck, ReceiveSession, ShareSession, SiteSession } from '../types';
import { loadThemeMode, setThemeMode as persistThemeMode, type ThemeMode } from '../utils/theme';

// =============================================================================
// Global drag-drop handler registry.
// =============================================================================
// Tauri's webview intercepts OS-level file drops only when the JS listener is
// attached. To survive panel unmounts (SharesPanel -> HistoryPanel etc.), we
// register the listener exactly once at app startup and forward events to a
// callback the active panel installs.

let dropHandler: ((paths: string[]) => void) | null = null;

export function setDropHandler(handler: ((paths: string[]) => void) | null) {
  dropHandler = handler;
}

export function getDropHandler() {
  return dropHandler;
}

type ToastKind = 'info' | 'success' | 'error';
type Toast = { id: number; kind: ToastKind; text: string };
type ReceiveUpdateEvent = { receiver: ReceiveSession; filename: string };

type ReactiveState = {
  ready: boolean;
  initial: InitialState | null;
  shares: ShareSession[];
  sites: SiteSession[];
  receivers: ReceiveSession[];
  history: AccessRecord[];
  ngrokUrls: Record<string, string>;
  toasts: Toast[];
  fontSize: number;
  theme: ThemeMode;
};

const FONT_KEY = 'lan:fontSize';

function loadFontSize(): number {
  if (typeof localStorage === 'undefined') return 13;
  const raw = localStorage.getItem(FONT_KEY);
  const n = raw ? Number.parseInt(raw, 10) : NaN;
  return Number.isFinite(n) && n >= 11 && n <= 18 ? n : 13;
}

function persistFontSize(n: number) {
  if (typeof localStorage !== 'undefined') {
    localStorage.setItem(FONT_KEY, String(n));
  }
  if (typeof document !== 'undefined') {
    document.documentElement.style.setProperty('--font-base-size', n + 'px');
  }
}

const state = reactive<ReactiveState>({
  ready: false,
  initial: null,
  shares: [],
  sites: [],
  receivers: [],
  history: [],
  ngrokUrls: {},
  toasts: [],
  fontSize: loadFontSize(),
  theme: loadThemeMode(),
});

function mutate(fn: (s: ReactiveState) => void) {
  fn(state);
}

let toastSeq = 1;
let unlisten: UnlistenFn | null = null;
let receiverUnlisten: UnlistenFn | null = null;
let ipRefreshTimer: number | null = null;
export async function refreshLocalIp(): Promise<string | null> {
  try {
    const ip = await invoke<string>('refresh_local_ip');
    mutate((s) => {
      if (s.initial) {
        s.initial = { ...s.initial, local_ip: ip };
      }
    });
    return ip;
  } catch (e) {
    // best-effort; keep the previous IP
    console.warn('refreshLocalIp failed', e);
    return null;
  }
}

function startIpRefresh() {
  if (ipRefreshTimer !== null) return;
  // Re-detect every 30 s and whenever the window regains focus.
  ipRefreshTimer = window.setInterval(() => { void refreshLocalIp(); }, 30_000);
  window.addEventListener('focus', refreshLocalIp);
}

function stopIpRefresh() {
  if (ipRefreshTimer !== null) {
    window.clearInterval(ipRefreshTimer);
    ipRefreshTimer = null;
  }
  window.removeEventListener('focus', refreshLocalIp);
}

export async function initAppState() {
  if (state.ready) return;
  persistFontSize(state.fontSize);

  const initial = await invoke<InitialState>('app_initial_state');
  mutate((s) => {
    s.initial = initial;
    s.shares = initial.shares;
    s.sites = initial.sites;
    s.receivers = initial.receivers;
    s.history = initial.history;
    s.ngrokUrls = {};
    s.ready = true;
  });

  let fastToast: { id: string; time: number } | null = null;
  unlisten = await listen<AccessRecord>('share-access', (event) => {
    mutate((s) => { s.history = [event.payload, ...s.history].slice(0, 500); });
    if (event.payload.kind === 'fast') {
      const now = Date.now();
      if (!fastToast || fastToast.id !== event.payload.share_id || now - fastToast.time > 2000) {
        pushToast('success', '收到高速文件：' + event.payload.share_name);
        fastToast = { id: event.payload.share_id, time: now };
      }
    } else if (event.payload.kind === 'receive') {
      pushToast('success', '收到文件：' + event.payload.share_name);
    } else {
      pushToast('info', event.payload.peer + ' 下载了 ' + event.payload.share_name);
    }
  });

  receiverUnlisten = await listen<ReceiveUpdateEvent>('receiver-updated', (event) => {
    const { receiver: updated } = event.payload;
    mutate((s) => {
      s.receivers = s.receivers.map((receiver) =>
        receiver.id === updated.id ? updated : receiver,
      );
    });
  });

  // Register a one-shot drag-drop listener on the webview. The actual handler
  // (which forwards paths to Rust) is set by whichever panel is active via
  // `setDropHandler`. This means drops work regardless of which tab the user
  // is on when they drag.
  try {
    const webview = await import('@tauri-apps/api/webview');
    const wv = webview.getCurrentWebview();
    const dropUnlisten = await wv.onDragDropEvent((event) => {
      const payload = (event as { payload: { type: string; paths?: string[] } }).payload;
      if (payload.type === 'drop') {
        const handler = getDropHandler();
        if (handler) handler(payload.paths ?? []);
      }
    });
    // Stash so disposeAppState can clean up.
    (unlisten as any).__dropUnlisten = dropUnlisten;
  } catch (e) {
    console.warn('global drag-drop listener failed', e);
  }

  startIpRefresh();
}

export function disposeAppState() {
  if (unlisten) {
    const dropUnlisten = (unlisten as any).__dropUnlisten;
    if (typeof dropUnlisten === 'function') dropUnlisten();
    unlisten();
    unlisten = null;
  }
  if (receiverUnlisten) {
    receiverUnlisten();
    receiverUnlisten = null;
  }
  stopIpRefresh();
  setDropHandler(null);
}

export function useAppState() {
  return readonly(state);
}

export async function refreshShares() {
  const list = await invoke<ShareSession[]>('list_shares');
  mutate((s) => { s.shares = list; });
}

export async function createShare(path: string) {
  const session = await invoke<ShareSession>('create_share', { path });
  mutate((s) => { s.shares = [session, ...s.shares]; });
  return session;
}

export async function removeShare(id: string) {
  await invoke<void>('remove_share', { id });
  mutate((s) => {
    s.shares = s.shares.filter((x) => x.id !== id);
    delete s.ngrokUrls['share:' + id];
  });
}

export async function clearShares() {
  await invoke<void>('clear_shares');
  mutate((s) => {
    s.shares = [];
    for (const key of Object.keys(s.ngrokUrls)) {
      if (key.startsWith('share:')) delete s.ngrokUrls[key];
    }
  });
  pushToast('info', '已停止全部分享');
}

export async function refreshSites() {
  const list = await invoke<SiteSession[]>('list_sites');
  mutate((s) => { s.sites = list; });
}

export async function createSite(path: string) {
  const session = await invoke<SiteSession>('create_site', { path });
  mutate((s) => {
    if (!s.sites.some((x) => x.id === session.id)) {
      s.sites = [session, ...s.sites];
    }
  });
  return session;
}

export async function removeSite(id: string) {
  await invoke<void>('remove_site', { id });
  mutate((s) => {
    s.sites = s.sites.filter((x) => x.id !== id);
    delete s.ngrokUrls['site:' + id];
  });
}

export async function clearSites() {
  await invoke<void>('clear_sites');
  mutate((s) => {
    s.sites = [];
    for (const key of Object.keys(s.ngrokUrls)) {
      if (key.startsWith('site:')) delete s.ngrokUrls[key];
    }
  });
  pushToast('info', '已移除全部站点');
}

export async function refreshReceivers() {
  const list = await invoke<ReceiveSession[]>('list_receivers');
  mutate((s) => { s.receivers = list; });
}

export async function createReceiver(
  name: string,
  extensions: string[],
  encryption: 'none' | 'common' | 'custom',
  customPassword?: string,
): Promise<ReceiveSession> {
  const session = await invoke<ReceiveSession>('create_receiver', {
    name,
    extensions,
    encryption,
    customPassword: customPassword?.trim() || null,
  });
  mutate((s) => {
    if (!s.receivers.some((x) => x.id === session.id)) {
      s.receivers = [session, ...s.receivers];
    }
  });
  return session;
}

export async function updateReceiver(
  id: string,
  name: string,
  extensions: string[],
  encryption: 'none' | 'common' | 'custom',
  customPassword?: string,
): Promise<ReceiveSession> {
  const updated = await invoke<ReceiveSession>('update_receiver', {
    id,
    name,
    extensions,
    encryption,
    customPassword: customPassword?.trim() || null,
  });
  mutate((s) => {
    s.receivers = s.receivers.map((receiver) =>
      receiver.id === updated.id ? updated : receiver,
    );
  });
  return updated;
}

export async function removeReceiver(id: string) {
  await invoke<void>('remove_receiver', { id });
  mutate((s) => {
    s.receivers = s.receivers.filter((x) => x.id !== id);
    delete s.ngrokUrls['receive:' + id];
  });
}

export async function clearReceivers() {
  await invoke<void>('clear_receivers');
  mutate((s) => {
    s.receivers = [];
    for (const key of Object.keys(s.ngrokUrls)) {
      if (key.startsWith('receive:')) delete s.ngrokUrls[key];
    }
  });
  pushToast('info', '已移除全部接收卡片');
}

export async function setReceiveCommonPassword(password: string) {
  const next = password.trim() || null;
  await invoke<void>('set_receive_common_password', { password });
  mutate((s) => {
    if (s.initial) {
      s.initial = { ...s.initial, receive_common_password: next };
    }
  });
}

export async function startReceiveTunnel(id: string): Promise<string> {
  const url = await invoke<string>('start_receiver_tunnel', { id });
  mutate((s) => { s.ngrokUrls['receive:' + id] = url; });
  return url;
}

export async function stopReceiveTunnel(id: string): Promise<void> {
  await invoke<void>('stop_receiver_tunnel', { id });
  mutate((s) => { delete s.ngrokUrls['receive:' + id]; });
}

export async function openReceiveDir(id: string) {
  return invoke<void>('open_receive_dir', { id });
}

export async function fastStart(port?: number): Promise<number> {
  return invoke<number>('fast_start', { port });
}

export async function fastStop(): Promise<void> {
  await invoke<void>('fast_stop');
}

export async function fastStatus(): Promise<number | null> {
  return invoke<number | null>('fast_status');
}

export async function fastDiscover(timeoutMs?: number): Promise<FastPeer[]> {
  return invoke<FastPeer[]>('fast_discover', { timeoutMs });
}

export async function fastSend(target: string, paths: string[]): Promise<string> {
  return invoke<string>('fast_send', { target, paths });
}

export async function fastOpenReceiveDir(): Promise<void> {
  return invoke<void>('fast_open_receive_dir');
}

export async function fastListReceived(): Promise<FastReceivedFile[]> {
  return invoke<FastReceivedFile[]>('fast_received_files');
}

export async function fastDeleteReceived(paths: string[]): Promise<void> {
  await invoke<void>('fast_delete_received', { paths });
}

export async function fastClearReceived(): Promise<void> {
  await invoke<void>('fast_clear_received');
}

export async function fastSentHistory(): Promise<FastSentRecord[]> {
  return invoke<FastSentRecord[]>('fast_sent_history');
}

export async function fastSaveSentHistory(records: FastSentRecord[]): Promise<void> {
  await invoke<void>('fast_save_sent_history', { records });
}

export async function fastClearSentHistory(): Promise<void> {
  await invoke<void>('fast_clear_sent_history');
}

export async function openPath(path: string) {
  return invoke<void>('open_path', { path });
}

export async function clearHistory() {
  await invoke<void>('clear_history');
  mutate((s) => { s.history = []; });
  pushToast('info', '已清空下载记录');
}

export async function removeHistory(id: string) {
  await invoke<void>('remove_history_record', { id });
  mutate((s) => { s.history = s.history.filter((x) => x.id !== id); });
  pushToast('info', '记录已删除');
}

export async function getSaveDir(): Promise<string> {
  return invoke<string>('get_save_dir');
}

export async function setSaveDir(path: string): Promise<string> {
  const resolved = await invoke<string>('set_save_dir', { path });
  mutate((s) => {
    if (s.initial) s.initial = { ...s.initial, save_dir: resolved };
  });
  return resolved;
}

export async function setSharePort(port: number): Promise<number> {
  const bound = await invoke<number>('set_share_port', { port });
  mutate((s) => {
    for (const key of Object.keys(s.ngrokUrls)) {
      if (key.startsWith('share:')) delete s.ngrokUrls[key];
    }
    if (s.initial) {
      s.initial = { ...s.initial, port: bound, share_port: port };
    }
  });
  return bound;
}

export async function setSitePort(port: number): Promise<number> {
  const bound = await invoke<number>('set_site_port', { port });
  await refreshSites();
  mutate((s) => {
    for (const key of Object.keys(s.ngrokUrls)) {
      if (key.startsWith('site:')) delete s.ngrokUrls[key];
    }
    if (s.initial) {
      s.initial = { ...s.initial, site_port: port };
    }
  });
  return bound;
}

export async function setFastPort(port: number): Promise<number> {
  const bound = await invoke<number>('set_fast_port', { port });
  mutate((s) => {
    if (s.initial) {
      s.initial = { ...s.initial, fast_port: bound };
    }
  });
  return bound;
}

export async function setNgrokAuthtoken(token: string): Promise<void> {
  const before = state.initial?.ngrok_authtoken ?? null;
  const next = token.trim() || null;
  await invoke<void>('set_ngrok_authtoken', { token });
  mutate((s) => {
    if (before !== next) s.ngrokUrls = {};
    if (s.initial) {
      s.initial = { ...s.initial, ngrok_authtoken: next };
    }
  });
}

export async function startShareTunnel(id: string): Promise<string> {
  const url = await invoke<string>('start_share_tunnel', { id });
  mutate((s) => { s.ngrokUrls['share:' + id] = url; });
  return url;
}

export async function stopShareTunnel(id: string): Promise<void> {
  await invoke<void>('stop_share_tunnel', { id });
  mutate((s) => { delete s.ngrokUrls['share:' + id]; });
}

export async function startSiteTunnel(id: string): Promise<string> {
  const url = await invoke<string>('start_site_tunnel', { id });
  mutate((s) => { s.ngrokUrls['site:' + id] = url; });
  return url;
}

export async function stopSiteTunnel(id: string): Promise<void> {
  await invoke<void>('stop_site_tunnel', { id });
  mutate((s) => { delete s.ngrokUrls['site:' + id]; });
}

export function setFontSize(n: number) {
  const clamped = Math.min(18, Math.max(11, Math.round(n)));
  mutate((s) => { s.fontSize = clamped; });
  persistFontSize(clamped);
}

export function setThemeMode(mode: ThemeMode) {
  persistThemeMode(mode);
  mutate((s) => { s.theme = mode; });
}

export function pushToast(kind: ToastKind, text: string) {
  const id = toastSeq++;
  mutate((s) => { s.toasts.push({ id, kind, text }); });
  setTimeout(() => {
    mutate((s) => { s.toasts = s.toasts.filter((t) => t.id !== id); });
  }, 3500);
}

export function buildShareUrl(localIp: string, port: number, id: string, suffix = '') {
  const base = 'http://' + localIp + ':' + port + '/s/' + id;
  return suffix ? base + '/' + suffix : base;
}

export function buildSiteUrl(localIp: string, port: number, suffix = '') {
  const base = 'http://' + localIp + ':' + port + '/';
  return suffix ? base + suffix : base;
}

/**
 * Loopback URL for opening a site in the local machine's browser.
 * Unlike the LAN URL (which depends on the detected interface IP, firewall
 * rules and VPN routing), 127.0.0.1 always reaches the embedded server.
 */
export function buildLoopbackUrl(port: number, suffix = '') {
  const base = 'http://127.0.0.1:' + port + '/';
  return suffix ? base + suffix : base;
}

export function buildReceiveUrl(localIp: string, port: number, id: string) {
  return 'http://' + localIp + ':' + port + '/r/' + id;
}

// ============================================================================
// Rust-driven file-system operations.
// ============================================================================
// The Rust backend owns all access to the real filesystem so that quoting,
// normalisation, and existence checks happen in one place. The frontend
// receives fully validated `PathCheck` / `ShareSession` objects.

export async function checkPaths(paths: string[]): Promise<PathCheck[]> {
  return invoke<PathCheck[]>('check_paths', { paths });
}

export async function readFileMeta(path: string): Promise<PathCheck> {
  return invoke<PathCheck>('read_file_meta', { path });
}

/**
 * Convert a list of raw paths (possibly quoted, possibly with mixed
 * separators) into a list of share sessions, creating new shares on
 * the Rust side. Existing shares pointing at the same canonical path are
 * reused instead of duplicated.
 */
export async function resolveSharePaths(paths: string[]): Promise<ShareSession[]> {
  if (!paths.length) return [];
  const sessions = await invoke<ShareSession[]>('resolve_share_paths', { paths });
  mutate((s) => {
    // Merge with existing shares, dedup by id.
    const seen = new Set(s.shares.map((x) => x.id));
    for (const sess of sessions) {
      if (!seen.has(sess.id)) {
        s.shares = [sess, ...s.shares];
        seen.add(sess.id);
      }
    }
  });
  return sessions;
}
