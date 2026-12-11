<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { Copy, ExternalLink, File, Folder, FolderOpen, Globe, Link2, Monitor, QrCode, Trash2, X } from '@lucide/vue';
import { toDataURL } from 'qrcode';
import { openPath, pushToast } from '../composables/useAppState';
import { formatBytes, formatTimestamp } from '../utils/format';
import type { ShareSession } from '../types';

const props = defineProps<{
  share: ShareSession;
  url: string;
  ngrokUrl?: string;
  /** Loopback (127.0.0.1) address used by the "open on this machine" button. */
  loopbackUrl?: string;
  selected?: boolean;
  removeLabel?: string;
  tunnelBusy?: boolean;
}>();

const emit = defineEmits<{
  (e: 'select'): void;
  (e: 'remove'): void;
  (e: 'toggle-tunnel'): void;
}>();

const isFolder = computed(() => props.share.kind === 'folder');
const localUrl = computed(() => props.loopbackUrl ?? '');
const displayPath = computed(() =>
  props.share.path
    .replace(/^\\\\\?\\UNC\\/, '\\\\')
    .replace(/^\\\\\?\\/, ''),
);

const qrOpen = ref(false);
const qrMode = ref<'local' | 'public'>('local');
const activeQrUrl = computed(() =>
  qrMode.value === 'public' && props.ngrokUrl ? props.ngrokUrl : props.url,
);
const qrUrl = ref(props.url);
const qrDataUrl = ref('');
const qrLoading = ref(false);
const qrError = ref('');
let qrKeydown: ((e: KeyboardEvent) => void) | null = null;

async function renderQr() {
  qrUrl.value = activeQrUrl.value;
  qrLoading.value = true;
  qrError.value = '';
  qrDataUrl.value = '';
  try {
    qrDataUrl.value = await toDataURL(activeQrUrl.value, {
      width: 280,
      margin: 2,
      errorCorrectionLevel: 'M',
      color: { dark: '#000000', light: '#ffffff' },
    });
  } catch (err) {
    qrError.value = '二维码生成失败：' + String(err);
  } finally {
    qrLoading.value = false;
  }
}

async function openQrPreview() {
  qrMode.value = 'local';
  qrOpen.value = true;
  await renderQr();
}

async function selectQrMode(mode: 'local' | 'public') {
  if (qrMode.value === mode) return;
  qrMode.value = mode;
  await renderQr();
}

function closeQrPreview() {
  qrOpen.value = false;
  qrDataUrl.value = '';
  qrError.value = '';
}

watch(qrOpen, (open) => {
  if (open) {
    qrKeydown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeQrPreview();
    };
    window.addEventListener('keydown', qrKeydown);
  } else if (qrKeydown) {
    window.removeEventListener('keydown', qrKeydown);
    qrKeydown = null;
  }
});

watch([() => props.url, () => props.ngrokUrl], () => {
  if (qrOpen.value) void renderQr();
});

onBeforeUnmount(() => {
  if (qrKeydown) {
    window.removeEventListener('keydown', qrKeydown);
    qrKeydown = null;
  }
});

async function copyLink(url: string) {
  try {
    await navigator.clipboard.writeText(url);
    pushToast('success', '链接已复制');
  } catch (err) {
    pushToast('error', '复制失败：' + err);
  }
}

async function openInBrowser(url: string) {
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
  } catch (err) {
    pushToast('error', '无法打开浏览器：' + err);
  }
}

async function showInFolder(path: string) {
  try {
    await openPath(path);
  } catch (err) {
    pushToast('error', '无法打开：' + err);
  }
}
</script>

<template>
  <div
    class="rv-card group flex cursor-pointer flex-col gap-2.5 p-3"
    :class="selected ? 'rv-card-selected' : 'rv-card-hover'"
    @click="emit('select')"
  >
    <div class="flex items-start gap-3">
      <div
        class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg"
        :class="isFolder ? 'bg-[var(--color-icon-warning-soft)] text-[var(--color-icon-warning)]' : 'bg-[var(--color-icon-accent-soft)] text-[var(--color-icon-accent)]'"
      >
        <Folder v-if="isFolder" :size="18" />
        <File v-else :size="18" />
      </div>
      <div class="min-w-0 flex-1">
        <div class="truncate text-[13.5px] font-semibold" :title="share.name">{{ share.name }}</div>
        <div class="mt-1 flex flex-wrap items-center gap-2">
          <span class="select-all break-all rounded-md bg-[var(--color-accent-soft)] px-1.5 py-0.5 font-mono text-[10px] font-semibold leading-relaxed tabular-nums text-[var(--color-accent)]" :title="'卡片编号 ' + share.number">#{{ share.number }}</span>
          <span class="rounded-md bg-[var(--color-bg-panel)] px-1.5 py-0.5 font-mono text-[10.5px] tabular-nums text-[var(--color-text-subtle)]">{{ formatBytes(share.total_bytes || share.size) }}</span>
          <span class="text-[10.5px] text-[var(--color-text-subtle)]">{{ formatTimestamp(share.created_at) }}</span>
        </div>
      </div>
      <div class="flex items-center gap-0.5 opacity-70 transition group-hover:opacity-100">
        <button
          class="rv-icon-btn transition disabled:opacity-50"
          :class="ngrokUrl ? 'rv-icon-btn-on' : ''"
          :title="ngrokUrl ? '关闭公网访问' : '开启公网访问'"
          :disabled="tunnelBusy"
          @click.stop="emit('toggle-tunnel')"
        >
          <Globe :size="14" />
        </button>
        <button
          class="rv-icon-btn"
          title="二维码"
          @click.stop="openQrPreview"
        >
          <QrCode :size="14" />
        </button>
        <button
          class="rv-icon-btn"
          title="复制链接"
          @click.stop="copyLink(url)"
        >
          <Copy :size="14" />
        </button>
        <button
          class="rv-icon-btn"
          title="打开预览"
          @click.stop="openInBrowser(url)"
        >
          <ExternalLink :size="14" />
        </button>
        <button
          v-if="loopbackUrl"
          class="rv-icon-btn"
          title="本机打开 (127.0.0.1)"
          @click.stop="openInBrowser(localUrl)"
        >
          <Monitor :size="14" />
        </button>
        <button
          class="rv-icon-btn"
          title="定位文件"
          @click.stop="showInFolder(share.path)"
        >
          <FolderOpen :size="14" />
        </button>
        <button
          class="rv-icon-btn rv-icon-btn-danger"
          :title="props.removeLabel || '停止分享'"
          @click.stop="emit('remove')"
        >
          <Trash2 :size="14" />
        </button>
      </div>
    </div>
    <div class="rv-soft-row">
      <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-text-muted)]" :title="displayPath">{{ displayPath }}</span>
    </div>
    <div class="rv-soft-row">
      <Link2 :size="12" class="shrink-0 text-[var(--color-text-subtle)]" />
      <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] font-semibold text-[var(--color-text-muted)]">本地</span>
      <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-text-muted)]" :title="url">{{ url }}</span>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="复制本地链接"
        @click.stop="copyLink(url)"
      >
        <Copy :size="12" />
      </button>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="打开本地链接"
        @click.stop="openInBrowser(url)"
      >
        <ExternalLink :size="12" />
      </button>
    </div>
    <div
      v-if="loopbackUrl"
      class="rv-soft-row rv-soft-row-clickable cursor-pointer"
      title="在本机浏览器中打开 127.0.0.1 回环地址"
      @click.stop="openInBrowser(localUrl)"
    >
      <Monitor :size="12" class="shrink-0 text-[var(--color-text-subtle)]" />
      <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] font-semibold text-[var(--color-text-muted)]">本机</span>
      <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-text-muted)]" :title="localUrl">{{ localUrl }}</span>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="复制本机链接"
        @click.stop="copyLink(localUrl)"
      >
        <Copy :size="12" />
      </button>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="在本机浏览器打开"
        @click.stop="openInBrowser(localUrl)"
      >
        <ExternalLink :size="12" />
      </button>
    </div>
    <div v-if="ngrokUrl" class="flex items-center gap-2 rounded-lg border border-[var(--color-accent)]/30 bg-[var(--color-accent-soft)] px-3 py-1.5">
      <Globe :size="12" class="shrink-0 text-[var(--color-accent)]" />
      <span class="shrink-0 rounded bg-[var(--color-bg-hover)] px-1.5 py-0.5 text-[9.5px] font-semibold text-[var(--color-accent)]">公网</span>
      <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-text)]" :title="ngrokUrl">{{ ngrokUrl }}</span>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="复制公网链接"
        @click.stop="copyLink(ngrokUrl)"
      >
        <Copy :size="12" />
      </button>
      <button
        class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
        title="打开公网链接"
        @click.stop="openInBrowser(ngrokUrl)"
      >
        <ExternalLink :size="12" />
      </button>
    </div>
  </div>

  <Teleport to="body">
    <div
      v-if="qrOpen"
      class="fixed inset-0 z-[70] flex items-center justify-center bg-black/45 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="二维码"
      @click.self="closeQrPreview"
    >
      <div class="anim-rise w-[340px] max-w-full overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-bg-elevated)] shadow-[var(--shadow-popup)]">
        <div class="flex h-12 items-center justify-between border-b border-[var(--color-border-soft)] px-4">
          <div class="flex items-center gap-2 text-[13px] font-semibold">
            <QrCode :size="15" class="text-[var(--color-icon-accent)]" />
            二维码
          </div>
          <button
            class="rv-icon-btn"
            title="关闭"
            @click="closeQrPreview"
          >
            <X :size="15" />
          </button>
        </div>
        <div class="p-4">
          <div v-if="ngrokUrl" class="mb-3 flex items-center gap-1 rounded-lg bg-[var(--color-bg-panel)] p-1">
            <button
              class="flex h-7 flex-1 items-center justify-center gap-1.5 rounded-md text-[11.5px] font-medium transition disabled:opacity-50"
              :class="qrMode === 'local'
                ? 'bg-[var(--color-bg-elevated)] text-[var(--color-text)] shadow-sm'
                : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
              :disabled="qrLoading"
              @click="selectQrMode('local')"
            >
              <Link2 :size="12" />
              本地
            </button>
            <button
              class="flex h-7 flex-1 items-center justify-center gap-1.5 rounded-md text-[11.5px] font-medium transition disabled:opacity-50"
              :class="qrMode === 'public'
                ? 'bg-[var(--color-bg-elevated)] text-[var(--color-accent)] shadow-sm'
                : 'text-[var(--color-text-muted)] hover:text-[var(--color-text)]'"
              :disabled="qrLoading"
              @click="selectQrMode('public')"
            >
              <Globe :size="12" />
              公网
            </button>
          </div>
          <div class="flex items-center justify-center rounded-lg border border-[var(--color-border)] bg-white p-4">
            <img v-if="qrDataUrl" :src="qrDataUrl" alt="分享二维码" class="h-56 w-56" />
            <div v-else-if="qrLoading" class="flex h-56 w-56 items-center justify-center text-[12px] text-[var(--color-text-muted)]">生成中</div>
            <div v-else-if="qrError" class="flex h-56 w-56 items-center justify-center px-4 text-center text-[12px] text-[var(--color-danger)]">{{ qrError }}</div>
          </div>
          <div class="mt-3 flex items-center gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg-panel)] px-3 py-2">
            <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-text-muted)]" :title="qrUrl">{{ qrUrl }}</span>
            <button
              class="rv-icon-btn rv-icon-btn-sm shrink-0 text-[var(--color-text-subtle)]"
              title="复制链接"
              @click="copyLink(qrUrl)"
            >
              <Copy :size="12" />
            </button>
          </div>
        </div>
      </div>
    </div>
  </Teleport>
</template>
