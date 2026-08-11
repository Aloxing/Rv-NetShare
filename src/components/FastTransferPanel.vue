<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Check,
  Copy,
  FolderOpen,
  FolderPlus,
  Inbox,
  Play,
  RefreshCw,
  Search,
  Square,
  Trash2,
  Upload,
  X,
  Zap,
} from '@lucide/vue';
import {
  fastDiscover,
  fastClearReceived,
  fastDeleteReceived,
  fastClearSentHistory,
  fastListReceived,
  fastOpenReceiveDir,
  fastSaveSentHistory,
  fastSend,
  fastSentHistory,
  fastStart,
  fastStatus,
  fastStop,
  openPath,
  pushToast,
  useAppState,
} from '../composables/useAppState';
import { formatBytes } from '../utils/format';
import type { FastPeer, FastProgressEvent, FastReceivedEvent } from '../types';
import type { FastReceivedFile } from '../types';

type TransferView = 'receive' | 'send';

const state = useAppState();
type SentRecord = {
  id: string;
  kind: 'file' | 'folder';
  path: string;
  time: number;
  status: 'sending' | 'success' | 'failed';
};

const view = ref<TransferView>('receive');
const receiveFilter = ref<'all' | 'file' | 'folder'>('all');
const sendFilter = ref<'all' | 'file' | 'folder'>('all');
const servicePort = ref<number | null>(null);
const starting = ref(false);
const stopping = ref(false);
const discovering = ref(false);
const peers = ref<FastPeer[]>([]);
const targetInput = ref('');
const selectedItems = ref<{ path: string; kind: 'file' | 'folder' }[]>([]);
const sending = ref(false);
const lastTransferId = ref('');
const progress = ref<Record<string, FastProgressEvent>>({});
const received = ref<FastReceivedEvent[]>([]);
const receivedFromDisk = ref<FastReceivedFile[]>([]);
const sentHistory = ref<SentRecord[]>([]);
const selectedReceived = ref<{ kind: 'file' | 'folder'; path: string }[]>([]);
const selectedSent = ref<string[]>([]);
const receiveBatchMode = ref(false);
const sendBatchMode = ref(false);
const RECEIVE_PAGE_SIZE = 60;
const SEND_PAGE_SIZE = 12;
const receiveFolderPage = ref(1);
const receiveFilePage = ref(1);
const sendFolderPage = ref(1);
const sendFilePage = ref(1);

let progressUnlisten: UnlistenFn | null = null;
let receivedUnlisten: UnlistenFn | null = null;
let refreshTimer: number | null = null;
let refreshingReceived = false;

const selectedPaths = computed(() => selectedItems.value.map((item) => item.path));

interface ReceivedCard {
  id: string;
  sender: string;
  path: string;
  directory: string;
  root: string;
}

const receivedFileCards = computed<ReceivedCard[]>(() => {
  const map = new Map<string, ReceivedCard>();
  for (const file of receivedFromDisk.value) {
    if (file.source_kind !== 'file') continue;
    map.set(file.path, {
      id: 'disk-' + file.path,
      sender: '本机',
      path: file.path,
      directory: file.directory,
      root: file.root,
    });
  }
  for (const item of received.value) {
    if (item.folder) continue;
    for (const path of item.files) {
      if (!map.has(path)) {
        map.set(path, {
          id: item.transfer_id + path,
          sender: item.sender,
          path,
          directory: item.directory,
          root: item.directory,
        });
      }
    }
  }
  return [...map.values()];
});

const receivedFolderCards = computed(() => {
  const map = new Map<string, { directory: string; count: number; total: number }>();
  for (const file of receivedFromDisk.value) {
    if (file.source_kind !== 'folder') continue;
    const root = file.root || file.directory;
    const current = map.get(root) ?? {
      directory: root,
      count: 0,
      total: 0,
    };
    current.count += 1;
    current.total += file.size;
    map.set(root, current);
  }
  for (const item of received.value) {
    if (!item.folder) continue;
    map.set(item.directory, {
      directory: item.directory,
      count: item.files.length,
      total: 0,
    });
  }
  return [...map.values()].sort((a, b) => b.directory.localeCompare(a.directory));
});

const sentFiles = computed(() => sentHistory.value.filter((item) => item.kind === 'file'));
const sentFolders = computed(() => sentHistory.value.filter((item) => item.kind === 'folder'));

const filterOptions = [
  { key: 'all', label: '全部' },
  { key: 'file', label: '文件' },
  { key: 'folder', label: '文件夹' },
] as const;

const progressItems = computed(() =>
  Object.values(progress.value).sort((a, b) => b.sent_bytes - a.sent_bytes),
);

const receivedFoldersPage = computed(() =>
  receivedFolderCards.value.slice(
    (receiveFolderPage.value - 1) * RECEIVE_PAGE_SIZE,
    receiveFolderPage.value * RECEIVE_PAGE_SIZE,
  ),
);

const receivedCardsPage = computed(() =>
  receivedFileCards.value.slice(
    (receiveFilePage.value - 1) * RECEIVE_PAGE_SIZE,
    receiveFilePage.value * RECEIVE_PAGE_SIZE,
  ),
);

const sentFoldersPage = computed(() =>
  sentFolders.value.slice(
    (sendFolderPage.value - 1) * SEND_PAGE_SIZE,
    sendFolderPage.value * SEND_PAGE_SIZE,
  ),
);

const sentFilesPage = computed(() =>
  sentFiles.value.slice(
    (sendFilePage.value - 1) * SEND_PAGE_SIZE,
    sendFilePage.value * SEND_PAGE_SIZE,
  ),
);

function pageCount(total: number, size: number = RECEIVE_PAGE_SIZE) {
  return Math.max(1, Math.ceil(total / size));
}

watch(receiveFilter, () => {
  receiveFolderPage.value = 1;
  receiveFilePage.value = 1;
});

watch(sendFilter, () => {
  sendFolderPage.value = 1;
  sendFilePage.value = 1;
});

async function persistSentHistory() {
  try {
    await fastSaveSentHistory(sentHistory.value);
  } catch (err) {
    pushToast('error', '发送记录保存失败：' + err);
  }
}

function fileName(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || path;
}

function filePercent(item: FastProgressEvent) {
  return Math.min(
    100,
    Math.round((item.file_sent_bytes / Math.max(1, item.file_total_bytes)) * 100),
  );
}

function formatSpeed(bps: number) {
  return formatBytes(bps) + '/s';
}

async function copyPath(path: string) {
  try {
    await navigator.clipboard.writeText(path);
    pushToast('success', '路径已复制');
  } catch (err) {
    pushToast('error', '复制失败：' + err);
  }
}

async function openLocation(path: string) {
  try {
    await openPath(path);
  } catch (err) {
    pushToast('error', '无法打开位置：' + err);
  }
}

async function onStart() {
  if (starting.value) return;
  starting.value = true;
  try {
    servicePort.value = await fastStart(state.initial?.fast_port ?? 5443);
    pushToast('success', '高速接收服务已启动');
  } catch (err) {
    pushToast('error', String(err));
  } finally {
    starting.value = false;
  }
}

async function onStop() {
  if (stopping.value) return;
  stopping.value = true;
  try {
    await fastStop();
    servicePort.value = null;
    peers.value = [];
    pushToast('info', '高速接收服务已停止');
  } catch (err) {
    pushToast('error', String(err));
  } finally {
    stopping.value = false;
  }
}

async function onDiscover() {
  if (discovering.value) return;
  discovering.value = true;
  try {
    peers.value = await fastDiscover(900);
    if (!peers.value.length) {
      pushToast('info', '未发现局域网内的高速服务');
    }
  } catch (err) {
    pushToast('error', String(err));
  } finally {
    discovering.value = false;
  }
}

async function pickFiles() {
  try {
    const selected = await open({ multiple: true, directory: false });
    if (!selected) return;
    const list = Array.isArray(selected) ? selected : [selected];
    for (const path of list) {
      if (!selectedItems.value.some((item) => item.path === path)) {
        selectedItems.value.push({ path, kind: 'file' });
      }
    }
  } catch (err) {
    pushToast('error', String(err));
  }
}

async function pickFolders() {
  try {
    const selected = await open({ multiple: true, directory: true });
    if (!selected) return;
    const list = Array.isArray(selected) ? selected : [selected];
    for (const path of list) {
      if (!selectedItems.value.some((item) => item.path === path)) {
        selectedItems.value.push({ path, kind: 'folder' });
      }
    }
  } catch (err) {
    pushToast('error', String(err));
  }
}

async function onSend() {
  if (sending.value) return;
  const target = targetInput.value.trim();
  if (!target) {
    pushToast('error', '请输入接收端 IP:端口');
    return;
  }
  if (!selectedItems.value.length) {
    pushToast('error', '请先选择要发送的文件或文件夹');
    return;
  }
  sending.value = true;
  progress.value = {};
  const now = Date.now();
  const records: SentRecord[] = selectedItems.value.map((item, index) => ({
    id: `${now}-${index}-${item.path}`,
    kind: item.kind,
    path: item.path,
    time: now,
    status: 'sending',
  }));
  sentHistory.value = [...records, ...sentHistory.value].slice(0, 200);
  await persistSentHistory();
  try {
    const id = await fastSend(target, selectedPaths.value);
    lastTransferId.value = id;
    selectedItems.value = [];
    updateSentStatus(records.map((r) => r.id), 'success');
    await persistSentHistory();
    pushToast('success', '高速发送完成');
  } catch (err) {
    updateSentStatus(records.map((r) => r.id), 'failed');
    await persistSentHistory();
    pushToast('error', String(err));
  } finally {
    sending.value = false;
    progress.value = {};
  }
}

function updateSentStatus(ids: string[], status: SentRecord['status']) {
  sentHistory.value = sentHistory.value.map((item) =>
    ids.includes(item.id) ? { ...item, status } : item,
  );
}

async function clearSentHistory() {
  sentHistory.value = [];
  selectedSent.value = [];
  sendBatchMode.value = false;
  try {
    await fastClearSentHistory();
  } catch (err) {
    pushToast('error', '清空发送记录失败：' + err);
  }
}

function toggleReceiveBatchMode() {
  receiveBatchMode.value = !receiveBatchMode.value;
  if (!receiveBatchMode.value) selectedReceived.value = [];
}

function toggleSendBatchMode() {
  sendBatchMode.value = !sendBatchMode.value;
  if (!sendBatchMode.value) selectedSent.value = [];
}

async function refreshReceived(clearSelection = true) {
  receivedFromDisk.value = await fastListReceived();
  if (clearSelection) selectedReceived.value = [];
}

function isReceiveSelected(kind: 'file' | 'folder', path: string) {
  return selectedReceived.value.some((item) => item.kind === kind && item.path === path);
}

function toggleReceiveSelection(kind: 'file' | 'folder', path: string) {
  const exists = selectedReceived.value.some((item) => item.kind === kind && item.path === path);
  selectedReceived.value = exists
    ? selectedReceived.value.filter((item) => !(item.kind === kind && item.path === path))
    : [...selectedReceived.value, { kind, path }];
}

async function deleteSelectedReceived() {
  if (!selectedReceived.value.length) return;
  if (!confirm('确定删除选中的接收文件/文件夹？此操作会删除磁盘文件。')) return;
  try {
    await fastDeleteReceived(selectedReceived.value.map((item) => item.path));
    await refreshReceived();
    pushToast('success', '已删除选中接收记录');
  } catch (err) {
    pushToast('error', String(err));
  }
}

async function clearReceived() {
  if (!confirm('确定清空全部接收记录？此操作会删除磁盘文件。')) return;
  try {
    await fastClearReceived();
    await refreshReceived();
    receiveBatchMode.value = false;
    pushToast('success', '已清空接收记录');
  } catch (err) {
    pushToast('error', String(err));
  }
}

async function deleteReceivedItem(_kind: 'file' | 'folder', path: string) {
  if (!confirm('确定删除该接收项？此操作会删除磁盘文件。')) return;
  try {
    await fastDeleteReceived([path]);
    await refreshReceived();
    pushToast('success', '已删除');
  } catch (err) {
    pushToast('error', String(err));
  }
}

function isSentSelected(id: string) {
  return selectedSent.value.includes(id);
}

function toggleSentSelection(id: string) {
  selectedSent.value = isSentSelected(id)
    ? selectedSent.value.filter((item) => item !== id)
    : [...selectedSent.value, id];
}

function deleteSelectedSent() {
  if (!selectedSent.value.length) return;
  if (!confirm('确定删除选中的发送记录？')) return;
  sentHistory.value = sentHistory.value.filter((item) => !selectedSent.value.includes(item.id));
  selectedSent.value = [];
  void persistSentHistory();
}

function deleteSentItem(id: string) {
  sentHistory.value = sentHistory.value.filter((item) => item.id !== id);
  selectedSent.value = selectedSent.value.filter((item) => item !== id);
  void persistSentHistory();
}

onMounted(async () => {
  try {
    servicePort.value = await fastStatus();
  } catch (e) {
    console.warn('fast status failed', e);
  }
  try {
    await refreshReceived();
  } catch (e) {
    console.warn('fast received list failed', e);
  }
  try {
    sentHistory.value = await fastSentHistory();
  } catch (e) {
    console.warn('fast sent history failed', e);
  }
  try {
    progressUnlisten = await listen<FastProgressEvent>('fast-progress', (event) => {
      progress.value[event.payload.transfer_id] = event.payload;
    });
  } catch (e) {
    console.warn('fast progress listener failed', e);
  }
  try {
    receivedUnlisten = await listen<FastReceivedEvent>('fast-received', (event) => {
      received.value = [event.payload, ...received.value].slice(0, 50);
      const next = { ...progress.value };
      delete next[event.payload.transfer_id];
      progress.value = next;
      void refreshReceived(false);
    });
  } catch (e) {
    console.warn('fast received listener failed', e);
  }
  refreshTimer = window.setInterval(() => {
    if (refreshingReceived) return;
    refreshingReceived = true;
    void refreshReceived(false).finally(() => { refreshingReceived = false; });
  }, 2000);
});

onBeforeUnmount(() => {
  progressUnlisten?.();
  receivedUnlisten?.();
  if (refreshTimer !== null) {
    window.clearInterval(refreshTimer);
    refreshTimer = null;
  }
});
</script>

<template>
  <section class="flex h-full flex-col overflow-hidden">
    <div class="flex h-14 shrink-0 items-center justify-between border-b border-[var(--color-border-soft)] bg-[var(--color-bg-elevated)] px-5">
      <div class="flex items-center gap-2.5">
        <Zap :size="15" class="text-[var(--color-icon-accent)]" />
        <span class="text-[13px] font-semibold">高速直连</span>
        <div class="ml-3 flex h-8 items-center gap-1 rounded-lg bg-[var(--color-bg-panel)] p-0.5">
          <button
            class="flex h-7 items-center gap-1.5 rounded-md px-3 text-[11.5px] transition"
            :class="view === 'receive'
              ? 'bg-[var(--color-accent)] font-medium text-[var(--color-accent-fg)]'
              : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
            @click="view = 'receive'"
          >
            <Inbox :size="13" />
            接收
          </button>
          <button
            class="flex h-7 items-center gap-1.5 rounded-md px-3 text-[11.5px] transition"
            :class="view === 'send'
              ? 'bg-[var(--color-accent)] font-medium text-[var(--color-accent-fg)]'
              : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
            @click="view = 'send'"
          >
            <Upload :size="13" />
            发送
          </button>
        </div>
      </div>
      <span
        v-if="servicePort"
        class="rounded-full bg-[var(--color-success-soft)] px-2 py-0.5 text-[10.5px] font-semibold text-[var(--color-success)]"
      >
        端口 {{ servicePort }}
      </span>
      <span v-else class="rounded-full bg-[var(--color-bg-hover)] px-2 py-0.5 text-[10.5px] font-semibold text-[var(--color-text-subtle)]">
        未启动
      </span>
    </div>

    <div class="flex-1 overflow-auto p-4">
      <div v-if="view === 'receive'" class="space-y-3">
        <div class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="text-[12px] font-semibold">接收服务</div>
          <div class="mt-2.5 flex items-center gap-2">
            <button
              class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-lg bg-[var(--color-accent)] text-[11.5px] font-medium text-[var(--color-accent-fg)] transition hover:bg-[var(--color-accent-hover)] disabled:opacity-50"
              :disabled="starting || !!servicePort"
              @click="onStart"
            >
              <Play :size="13" />
              启动服务
            </button>
            <button
              class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent text-[11.5px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)] disabled:opacity-50"
              :disabled="stopping || !servicePort"
              @click="onStop"
            >
              <Square :size="12" />
              停止
            </button>
          </div>
        </div>

        <div class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
            <span class="text-[12px] font-semibold">接收记录</span>
            <div class="flex flex-wrap items-center gap-2">
              <div class="flex h-7 items-center gap-0.5 rounded-lg bg-[var(--color-bg-panel)] p-0.5">
                <button
                  v-for="option in filterOptions"
                  :key="option.key"
                  class="h-6 rounded-md px-2.5 text-[10.5px] transition"
                  :class="receiveFilter === option.key
                    ? 'bg-[var(--color-accent)] font-medium text-[var(--color-accent-fg)]'
                    : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
                  @click="receiveFilter = option.key"
                >
                  {{ option.label }}
                </button>
              </div>
              <button
                class="inline-flex h-7 items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent px-2.5 text-[11px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]"
                @click="toggleReceiveBatchMode"
              >
                <Trash2 :size="12" />
                {{ receiveBatchMode ? '取消' : '批量删除' }}
              </button>
              <button
                v-if="receiveBatchMode && selectedReceived.length"
                class="inline-flex h-7 items-center gap-1.5 rounded-lg border border-[var(--color-danger)]/40 bg-[var(--color-danger-soft)] px-2.5 text-[11px] text-[var(--color-danger)] transition hover:bg-[var(--color-danger)] hover:text-[var(--color-accent-fg)]"
                @click="deleteSelectedReceived"
              >
                <Trash2 :size="12" />
                删除选中 ({{ selectedReceived.length }})
              </button>
              <button
                class="inline-flex h-7 items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent px-2.5 text-[11px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]"
                @click="clearReceived"
              >
                <Trash2 :size="12" />
                清空
              </button>
              <button
                class="inline-flex h-7 items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent px-2.5 text-[11px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]"
                @click="fastOpenReceiveDir()"
              >
                <FolderOpen :size="12" />
                接收目录
              </button>
            </div>
          </div>

          <div v-if="receiveFilter !== 'file' && receivedFolderCards.length" class="mb-3">
            <div class="mb-1.5 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-[var(--color-text-subtle)]">文件夹</div>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
              <div
                v-for="folder in receivedFoldersPage"
                :key="folder.directory"
                class="group flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-warning)] hover:shadow-[var(--shadow-popup)]"
              >
                <div class="flex items-center gap-2">
                  <button
                    v-if="receiveBatchMode"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                    :class="isReceiveSelected('folder', folder.directory)
                      ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                      : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                    @click="toggleReceiveSelection('folder', folder.directory)"
                  >
                    <Check :size="11" />
                  </button>
                  <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-warning-soft)] text-[var(--color-icon-warning)]">
                    <FolderOpen :size="15" />
                  </div>
                  <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="folder.directory">{{ fileName(folder.directory) }}</span>
                  <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] text-[var(--color-text-subtle)]">{{ folder.count }} 个文件</span>
                </div>
                <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="folder.directory">{{ folder.directory }}</div>
                <div class="flex items-center justify-end gap-1.5 opacity-0 transition-opacity group-hover:opacity-100">
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="复制目录" @click="copyPath(folder.directory)">
                    <Copy :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="打开目录" @click="openLocation(folder.directory)">
                    <FolderOpen :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]" title="删除" @click="deleteReceivedItem('folder', folder.directory)">
                    <Trash2 :size="11" />
                  </button>
                </div>
              </div>
            </div>
            <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
              <span>共 {{ receivedFolderCards.length }} 项</span>
              <div class="flex items-center gap-1.5">
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFolderPage <= 1" @click="receiveFolderPage--">上一页</button>
                <span class="tabular-nums">{{ receiveFolderPage }} / {{ pageCount(receivedFolderCards.length) }}</span>
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFolderPage >= pageCount(receivedFolderCards.length)" @click="receiveFolderPage++">下一页</button>
              </div>
            </div>
          </div>

          <div v-if="receiveFilter !== 'folder' && receivedFileCards.length">
            <div class="mb-1.5 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-[var(--color-text-subtle)]">文件</div>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
              <div
                v-for="file in receivedCardsPage"
                :key="file.id"
                class="group flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-accent)] hover:shadow-[var(--shadow-popup)]"
              >
                <div class="flex items-center gap-2">
                  <button
                    v-if="receiveBatchMode"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                    :class="isReceiveSelected('file', file.path)
                      ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                      : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                    @click="toggleReceiveSelection('file', file.path)"
                  >
                    <Check :size="11" />
                  </button>
                  <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-accent-soft)] text-[var(--color-icon-accent)]">
                    <FolderOpen :size="15" />
                  </div>
                  <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="fileName(file.path)">{{ fileName(file.path) }}</span>
                </div>
                <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="file.path">{{ file.path }}</div>
                <div class="flex items-center justify-end gap-1.5 opacity-0 transition-opacity group-hover:opacity-100">
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="复制路径" @click="copyPath(file.path)">
                    <Copy :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="打开位置" @click="openLocation(file.path)">
                    <FolderOpen :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]" title="删除" @click="deleteReceivedItem('file', file.path)">
                    <Trash2 :size="11" />
                  </button>
                </div>
              </div>
            </div>
            <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
              <span>共 {{ receivedFileCards.length }} 项</span>
              <div class="flex items-center gap-1.5">
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFilePage <= 1" @click="receiveFilePage--">上一页</button>
                <span class="tabular-nums">{{ receiveFilePage }} / {{ pageCount(receivedFileCards.length) }}</span>
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFilePage >= pageCount(receivedFileCards.length)" @click="receiveFilePage++">下一页</button>
              </div>
            </div>
          </div>

          <div v-if="(receiveFilter === 'file' && !receivedFileCards.length) || (receiveFilter === 'folder' && !receivedFolderCards.length) || (receiveFilter === 'all' && !receivedFileCards.length && !receivedFolderCards.length)" class="rounded-lg border border-dashed border-[var(--color-border-strong)] bg-[var(--color-bg-panel)] px-3 py-6 text-center text-[11px] text-[var(--color-text-subtle)]">
            暂无接收记录
          </div>
        </div>

        <div v-if="false" class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 flex items-center justify-between">
            <span class="text-[12px] font-semibold">接收文件夹</span>
            <span class="text-[10.5px] text-[var(--color-text-subtle)]">{{ receivedFolderCards.length }} 个</span>
          </div>
          <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
            <div
              v-for="folder in receivedFoldersPage"
              :key="folder.directory"
              class="flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-warning)] hover:shadow-[var(--shadow-popup)]"
            >
              <div class="flex items-center gap-2">
                <button
                  v-if="receiveBatchMode"
                  class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                  :class="isReceiveSelected('folder', folder.directory)
                    ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                    : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                  @click="toggleReceiveSelection('folder', folder.directory)"
                >
                  <Check :size="11" />
                </button>
                <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-warning-soft)] text-[var(--color-icon-warning)]">
                  <FolderOpen :size="15" />
                </div>
                <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="folder.directory">{{ fileName(folder.directory) }}</span>
                <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] text-[var(--color-text-subtle)]">{{ folder.count }} 个文件</span>
              </div>
              <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="folder.directory">{{ folder.directory }}</div>
            </div>
          </div>
          <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
            <span>共 {{ receivedFolderCards.length }} 项</span>
            <div class="flex items-center gap-1.5">
              <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFolderPage <= 1" @click="receiveFolderPage--">上一页</button>
              <span class="tabular-nums">{{ receiveFolderPage }} / {{ pageCount(receivedFolderCards.length) }}</span>
              <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFolderPage >= pageCount(receivedFolderCards.length)" @click="receiveFolderPage++">下一页</button>
            </div>
          </div>
        </div>

        <div v-if="false" class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 flex items-center justify-between">
            <span class="text-[12px] font-semibold">接收文件</span>
            <span class="text-[10.5px] text-[var(--color-text-subtle)]">{{ receivedFileCards.length }} 个</span>
          </div>
          <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
            <div
              v-for="file in receivedCardsPage"
              :key="file.id"
              class="flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-accent)] hover:shadow-[var(--shadow-popup)]"
            >
              <div class="flex items-center gap-2">
                <button
                  v-if="receiveBatchMode"
                  class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                  :class="isReceiveSelected('file', file.path)
                    ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                    : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                  @click="toggleReceiveSelection('file', file.path)"
                >
                  <Check :size="11" />
                </button>
                <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-accent-soft)] text-[var(--color-icon-accent)]">
                  <FolderOpen :size="15" />
                </div>
                <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="fileName(file.path)">{{ fileName(file.path) }}</span>
              </div>
              <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="file.path">{{ file.path }}</div>
            </div>
          </div>
          <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
            <span>共 {{ receivedFileCards.length }} 项</span>
            <div class="flex items-center gap-1.5">
              <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFilePage <= 1" @click="receiveFilePage--">上一页</button>
              <span class="tabular-nums">{{ receiveFilePage }} / {{ pageCount(receivedFileCards.length) }}</span>
              <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="receiveFilePage >= pageCount(receivedFileCards.length)" @click="receiveFilePage++">下一页</button>
            </div>
          </div>
        </div>

        <div v-if="false" class="rounded-xl border border-dashed border-[var(--color-border-strong)] bg-[var(--color-bg-elevated)] p-10 text-center text-[12px] text-[var(--color-text-subtle)]">
          暂无接收记录
        </div>
      </div>

      <div v-else class="space-y-3">
        <div class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 flex items-center justify-between">
            <span class="text-[12px] font-semibold">发送</span>
            <button
              class="inline-flex h-7 items-center gap-1.5 rounded-lg px-2 text-[11px] text-[var(--color-accent)] transition hover:bg-[var(--color-accent-soft)] disabled:opacity-50"
              :disabled="discovering"
              @click="onDiscover"
            >
              <RefreshCw :size="12" :class="discovering ? 'animate-spin' : ''" />
              扫描设备
            </button>
          </div>
          <div class="flex items-center gap-2">
            <div class="rv-input-wrap h-9 min-w-0 flex-1">
              <Zap :size="13" class="shrink-0 text-[var(--color-text-subtle)]" />
              <input
                v-model="targetInput"
                type="text"
                placeholder="192.168.1.20:5443"
                class="rv-input text-[11.5px]"
              />
            </div>
          </div>
          <div v-if="peers.length" class="mt-2 flex flex-col gap-1.5">
            <button
              v-for="peer in peers"
              :key="peer.address"
              class="flex items-center gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg-panel)] px-2.5 py-2 text-left text-[11.5px] transition hover:border-[var(--color-border-strong)] hover:bg-[var(--color-bg-hover)]"
              @click="targetInput = peer.address"
            >
              <Search :size="12" class="shrink-0 text-[var(--color-icon-accent)]" />
              <span class="min-w-0 flex-1 truncate font-medium">{{ peer.name }}</span>
              <span class="font-mono text-[10.5px] text-[var(--color-text-subtle)]">{{ peer.address }}</span>
            </button>
          </div>
          <div class="mt-2.5 flex items-center gap-2">
            <button
              class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent text-[11.5px] text-[var(--color-text)] transition hover:bg-[var(--color-bg-hover)]"
              @click="pickFiles"
            >
              <Upload :size="13" />
              选择文件
            </button>
            <button
              class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-transparent text-[11.5px] text-[var(--color-text)] transition hover:bg-[var(--color-bg-hover)]"
              @click="pickFolders"
            >
              <FolderPlus :size="13" />
              选择文件夹
            </button>
          </div>
          <div v-if="selectedItems.length" class="mt-2.5 flex max-h-40 flex-col gap-1 overflow-auto">
            <div
              v-for="(item, index) in selectedItems"
              :key="item.path"
              class="flex items-center gap-2 rounded-lg bg-[var(--color-bg-panel)] px-2.5 py-1.5"
            >
              <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] font-semibold text-[var(--color-text-subtle)]">{{ item.kind === 'folder' ? '文件夹' : '文件' }}</span>
              <span class="min-w-0 flex-1 truncate font-mono text-[10.5px] text-[var(--color-text-muted)]" :title="item.path">{{ item.path }}</span>
              <button
                class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-[var(--color-text-subtle)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-danger)]"
                @click="selectedItems.splice(index, 1)"
              >
                <X :size="11" />
              </button>
            </div>
          </div>
          <button
            class="mt-3 inline-flex h-9 w-full items-center justify-center gap-1.5 rounded-lg bg-[var(--color-accent)] text-[12px] font-medium text-[var(--color-accent-fg)] transition hover:bg-[var(--color-accent-hover)] disabled:opacity-50"
            :disabled="sending || !targetInput.trim() || !selectedItems.length"
            @click="onSend"
          >
            <Play :size="13" />
            {{ sending ? '发送中...' : '开始高速发送' }}
          </button>
          <div v-if="lastTransferId" class="mt-2 truncate font-mono text-[10.5px] text-[var(--color-text-subtle)]">
            最近传输：{{ lastTransferId }}
          </div>
        </div>

        <div v-if="progressItems.length" class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 text-[12px] font-semibold">传输进度</div>
          <div class="flex flex-col gap-2">
            <div
              v-for="item in progressItems"
              :key="item.transfer_id + item.file"
              class="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5"
            >
              <div class="flex items-center justify-between gap-2 text-[11px]">
                <span class="min-w-0 flex-1 truncate font-medium" :title="item.file">{{ item.file }}</span>
                <span class="shrink-0 text-[var(--color-text-muted)]">{{ formatBytes(item.file_sent_bytes) }} / {{ formatBytes(item.file_total_bytes) }}</span>
              </div>
              <div class="mt-2 h-1.5 overflow-hidden rounded-full bg-[var(--color-bg-hover)]">
                <div class="h-full rounded-full bg-[var(--color-accent)] transition-all duration-200" :style="{ width: filePercent(item) + '%' }"></div>
              </div>
              <div class="mt-1.5 flex items-center justify-between text-[10.5px] text-[var(--color-text-subtle)]">
                <span>{{ filePercent(item) }}%</span>
                <span class="truncate">总 {{ formatBytes(item.sent_bytes) }} / {{ formatBytes(item.total_bytes) }} · {{ formatSpeed(item.speed_bps) }}</span>
              </div>
            </div>
          </div>
        </div>

        <div class="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] p-3 shadow-[var(--shadow-card)]">
          <div class="mb-2 flex items-center justify-between">
            <span class="text-[12px] font-semibold">发送记录</span>
            <div class="flex items-center gap-2">
              <div class="flex h-7 items-center gap-0.5 rounded-lg bg-[var(--color-bg-panel)] p-0.5">
                <button
                  v-for="option in filterOptions"
                  :key="option.key"
                  class="h-6 rounded-md px-2.5 text-[10.5px] transition"
                  :class="sendFilter === option.key
                    ? 'bg-[var(--color-accent)] font-medium text-[var(--color-accent-fg)]'
                    : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
                  @click="sendFilter = option.key"
                >
                  {{ option.label }}
                </button>
              </div>
              <button
                class="inline-flex h-7 items-center gap-1.5 rounded-lg px-2 text-[11px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]"
                @click="toggleSendBatchMode"
              >
                <Trash2 :size="12" />
                {{ sendBatchMode ? '取消' : '批量删除' }}
              </button>
              <button
                v-if="sendBatchMode && selectedSent.length"
                class="inline-flex h-7 items-center gap-1.5 rounded-lg px-2 text-[11px] text-[var(--color-danger)] transition hover:bg-[var(--color-danger-soft)]"
                @click="deleteSelectedSent"
              >
                <Trash2 :size="12" />
                删除选中 ({{ selectedSent.length }})
              </button>
              <button
                class="inline-flex h-7 items-center gap-1.5 rounded-lg px-2 text-[11px] text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]"
                @click="clearSentHistory"
              >
                <Trash2 :size="12" />
                清空
              </button>
            </div>
          </div>
          <div v-if="sendFilter !== 'file' && sentFolders.length" class="mb-3">
            <div class="mb-1.5 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-[var(--color-text-subtle)]">文件夹</div>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
              <div
                v-for="item in sentFoldersPage"
                :key="item.id"
                class="group flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-warning)] hover:shadow-[var(--shadow-popup)]"
              >
                <div class="flex items-center gap-2">
                  <button
                    v-if="sendBatchMode"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                    :class="isSentSelected(item.id)
                      ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                      : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                    @click="toggleSentSelection(item.id)"
                  >
                    <Check :size="11" />
                  </button>
                  <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-warning-soft)] text-[var(--color-icon-warning)]">
                    <FolderOpen :size="15" />
                  </div>
                  <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="item.path">{{ fileName(item.path) }}</span>
                  <span
                    class="shrink-0 rounded px-1.5 py-0.5 text-[9.5px] font-semibold"
                    :class="item.status === 'success'
                      ? 'bg-[var(--color-success-soft)] text-[var(--color-success)]'
                      : item.status === 'failed'
                        ? 'bg-[var(--color-danger-soft)] text-[var(--color-danger)]'
                        : 'bg-[var(--color-accent-soft)] text-[var(--color-accent)]'"
                  >
                    {{ item.status === 'success' ? '成功' : item.status === 'failed' ? '失败' : '发送中' }}
                  </span>
                </div>
                <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="item.path">{{ item.path }}</div>
                <div class="flex items-center justify-end gap-1.5 opacity-0 transition-opacity group-hover:opacity-100">
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="复制路径" @click="copyPath(item.path)">
                    <Copy :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="打开位置" @click="openLocation(item.path)">
                    <FolderOpen :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]" title="删除" @click="deleteSentItem(item.id)">
                    <Trash2 :size="11" />
                  </button>
                </div>
              </div>
            </div>
            <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
              <span>共 {{ sentFolders.length }} 项</span>
              <div class="flex items-center gap-1.5">
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="sendFolderPage <= 1" @click="sendFolderPage--">上一页</button>
                <span class="tabular-nums">{{ sendFolderPage }} / {{ pageCount(sentFolders.length, SEND_PAGE_SIZE) }}</span>
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="sendFolderPage >= pageCount(sentFolders.length, SEND_PAGE_SIZE)" @click="sendFolderPage++">下一页</button>
              </div>
            </div>
          </div>
          <div v-if="sendFilter !== 'folder' && sentFiles.length">
            <div class="mb-1.5 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-[var(--color-text-subtle)]">文件</div>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
              <div
                v-for="item in sentFilesPage"
                :key="item.id"
                class="group flex min-h-[92px] min-w-0 flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-panel)] p-2.5 transition duration-150 hover:-translate-y-0.5 hover:border-[var(--color-icon-accent)] hover:shadow-[var(--shadow-popup)]"
              >
                <div class="flex items-center gap-2">
                  <button
                    v-if="sendBatchMode"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded border transition"
                    :class="isSentSelected(item.id)
                      ? 'border-[var(--color-accent)] bg-[var(--color-accent)] text-[var(--color-accent-fg)]'
                      : 'border-[var(--color-border-strong)] bg-transparent text-transparent hover:border-[var(--color-accent)]'"
                    @click="toggleSentSelection(item.id)"
                  >
                    <Check :size="11" />
                  </button>
                  <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-icon-accent-soft)] text-[var(--color-icon-accent)]">
                    <Upload :size="15" />
                  </div>
                  <span class="min-w-0 flex-1 truncate text-[11px] font-medium" :title="item.path">{{ fileName(item.path) }}</span>
                  <span
                    class="shrink-0 rounded px-1.5 py-0.5 text-[9.5px] font-semibold"
                    :class="item.status === 'success'
                      ? 'bg-[var(--color-success-soft)] text-[var(--color-success)]'
                      : item.status === 'failed'
                        ? 'bg-[var(--color-danger-soft)] text-[var(--color-danger)]'
                        : 'bg-[var(--color-accent-soft)] text-[var(--color-accent)]'"
                  >
                    {{ item.status === 'success' ? '成功' : item.status === 'failed' ? '失败' : '发送中' }}
                  </span>
                </div>
                <div class="truncate font-mono text-[10px] text-[var(--color-text-subtle)]" :title="item.path">{{ item.path }}</div>
                <div class="flex items-center justify-end gap-1.5 opacity-0 transition-opacity group-hover:opacity-100">
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="复制路径" @click="copyPath(item.path)">
                    <Copy :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]" title="打开位置" @click="openLocation(item.path)">
                    <FolderOpen :size="11" />
                  </button>
                  <button class="flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-muted)] transition hover:bg-[var(--color-danger-soft)] hover:text-[var(--color-danger)]" title="删除" @click="deleteSentItem(item.id)">
                    <Trash2 :size="11" />
                  </button>
                </div>
              </div>
            </div>
            <div class="mt-2 flex items-center justify-between text-[11px] text-[var(--color-text-muted)]">
              <span>共 {{ sentFiles.length }} 项</span>
              <div class="flex items-center gap-1.5">
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="sendFilePage <= 1" @click="sendFilePage--">上一页</button>
                <span class="tabular-nums">{{ sendFilePage }} / {{ pageCount(sentFiles.length, SEND_PAGE_SIZE) }}</span>
                <button class="rounded-md px-2 py-1 transition hover:bg-[var(--color-bg-hover)] disabled:opacity-40" :disabled="sendFilePage >= pageCount(sentFiles.length, SEND_PAGE_SIZE)" @click="sendFilePage++">下一页</button>
              </div>
            </div>
          </div>
          <div v-if="(sendFilter === 'file' && !sentFiles.length) || (sendFilter === 'folder' && !sentFolders.length) || (sendFilter === 'all' && !sentFiles.length && !sentFolders.length)" class="rounded-lg border border-dashed border-[var(--color-border-strong)] bg-[var(--color-bg-panel)] px-3 py-6 text-center text-[11px] text-[var(--color-text-subtle)]">
            暂无发送记录
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
