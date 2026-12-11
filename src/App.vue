<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import { FolderDown } from '@lucide/vue';
import AppNavBar from './components/AppNavBar.vue';
import AppTitleBar from './components/AppTitleBar.vue';
import AppStatusBar from './components/AppStatusBar.vue';
import SharesPanel from './components/SharesPanel.vue';
import SitesPanel from './components/SitesPanel.vue';
import ReceivePanel from './components/ReceivePanel.vue';
import FastTransferPanel from './components/FastTransferPanel.vue';
import HistoryPanel from './components/HistoryPanel.vue';
import SettingsPanel from './components/SettingsPanel.vue';
import ToastStack from './components/ToastStack.vue';
import { disposeAppState, initAppState, useAppState } from './composables/useAppState';
import type { Tab } from './types';

const activeTab = ref<Tab>('shares');
const isDragging = ref(false);
const state = useAppState();

let dragVisualUnlisten: (() => void) | null = null;

onMounted(async () => {
  try {
    await initAppState();
    await nextTick();
  } finally {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      const win = getCurrentWindow();
      await win.show();
      await win.setFocus();
    } catch (e) {
      console.warn('show window failed', e);
    }
  }
  try {
    const { getCurrentWebview } = await import('@tauri-apps/api/webview');
    dragVisualUnlisten = await getCurrentWebview().onDragDropEvent((event) => {
      const payload = (event as { payload: { type: string } }).payload;
      isDragging.value = payload.type === 'enter' || payload.type === 'over';
    });
  } catch (e) { console.warn('visual drag listener failed', e); }
});

onBeforeUnmount(() => {
  disposeAppState();
  if (dragVisualUnlisten) dragVisualUnlisten();
});

const shareCount = computed(() => state.shares.length);
const siteCount = computed(() => state.sites.length);
const receiveCount = computed(() => state.receivers.length);
const historyCount = computed(() => state.history.length);

const activePanel = computed(() => {
  switch (activeTab.value) {
    case 'shares': return SharesPanel;
    case 'sites': return SitesPanel;
    case 'receive': return ReceivePanel;
    case 'fast': return FastTransferPanel;
    case 'history': return HistoryPanel;
    case 'settings': return SettingsPanel;
    default: return SharesPanel;
  }
});
</script>

<template>
  <div class="fixed inset-0 flex flex-col overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-bg)] text-[var(--color-text)]">
    <AppTitleBar />
    <AppNavBar :active="activeTab" @change="(t) => activeTab = t" />

    <main class="flex flex-1 flex-col overflow-hidden">
      <div class="flex-1 overflow-hidden">
        <KeepAlive>
          <component :is="activePanel" />
        </KeepAlive>
      </div>
    </main>

    <div
      v-show="isDragging"
      class="pointer-events-none fixed inset-3 z-50 flex items-center justify-center rounded-2xl border-2 border-dashed border-[var(--color-accent)] bg-[var(--color-bg)]/85 backdrop-blur-md"
    >
      <div class="flex flex-col items-center gap-3 text-center">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl bg-[var(--color-accent-soft)] text-[var(--color-accent)]">
          <FolderDown :size="26" />
        </div>
        <div class="text-[15px] font-semibold">松开以添加分享</div>
      </div>
    </div>

    <AppStatusBar :shares="shareCount" :sites="siteCount" :receives="receiveCount" :history="historyCount" />
    <ToastStack />
  </div>
</template>
