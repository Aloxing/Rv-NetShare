<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { Moon, Sun } from '@lucide/vue';
import type { Tab } from '../types';
import { setThemeMode, useAppState } from '../composables/useAppState';

const props = defineProps<{ active: Tab }>();
const emit = defineEmits<{ (e: 'change', tab: Tab): void }>();
const state = useAppState();

interface Item { key: Tab; label: string; }

const items: Item[] = [
  { key: 'shares', label: '分享' },
  { key: 'sites', label: '站点' },
  { key: 'receive', label: '接收' },
  { key: 'fast', label: '高速' },
  { key: 'history', label: '记录' },
  { key: 'settings', label: '设置' },
];

const navRef = ref<HTMLElement | null>(null);
const itemRefs = ref<(HTMLElement | null)[]>([]);
const indicator = reactive({ left: 0, width: 0 });
let resizeObserver: ResizeObserver | null = null;
let onSystemTheme: (() => void) | null = null;
const darkMedia = window.matchMedia('(prefers-color-scheme: dark)');
const systemDark = ref(darkMedia.matches);
const isDark = computed(
  () => state.theme === 'dark' || (state.theme === 'system' && systemDark.value),
);

function toggleTheme() {
  setThemeMode(isDark.value ? 'light' : 'dark');
}

const indicatorStyle = computed(() => ({
  left: indicator.left + 'px',
  width: indicator.width + 'px',
}));

function setItemRef(el: unknown, index: number) {
  itemRefs.value[index] = el as HTMLElement | null;
}

async function updateIndicator() {
  await nextTick();
  const nav = navRef.value;
  if (!nav) return;
  const index = items.findIndex((item) => item.key === props.active);
  const el = itemRefs.value[index];
  if (!el) return;
  const navRect = nav.getBoundingClientRect();
  const rect = el.getBoundingClientRect();
  indicator.left = rect.left - navRect.left;
  indicator.width = rect.width;
}

onMounted(() => {
  void updateIndicator();
  resizeObserver = new ResizeObserver(() => void updateIndicator());
  if (navRef.value) resizeObserver.observe(navRef.value);
  onSystemTheme = () => { systemDark.value = darkMedia.matches; };
  darkMedia.addEventListener('change', onSystemTheme);
});

watch(() => props.active, () => { void updateIndicator(); });

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
  if (onSystemTheme) darkMedia.removeEventListener('change', onSystemTheme);
  onSystemTheme = null;
});
</script>

<template>
  <nav class="flex h-12 shrink-0 items-center justify-between border-b border-[var(--color-border-soft)] bg-[var(--color-bg-elevated)] px-5">
    <div ref="navRef" class="relative flex h-10 items-center rounded-full bg-[var(--color-bg-panel)] p-1 shadow-[inset_0_1px_2px_rgb(0_0_0/0.06)]">
      <div
        class="pointer-events-none absolute bottom-1 top-1 rounded-full bg-[var(--color-accent)] shadow-[var(--shadow-card)] transition-all duration-300 ease-out"
        :style="indicatorStyle"
      ></div>
      <button
        v-for="(item, index) in items"
        :key="item.key"
        :ref="(el) => setItemRef(el, index)"
        class="relative z-10 flex h-8 w-20 items-center justify-center rounded-full text-[13px] transition-all duration-150 active:scale-[0.97]"
        :class="props.active === item.key
          ? 'font-medium text-[var(--color-accent-fg)]'
          : 'text-[var(--color-text-muted)] hover:text-[var(--color-accent)]'"
        @click="emit('change', item.key)"
      >
        <span class="whitespace-nowrap">{{ item.label }}</span>
      </button>
    </div>
    <button
      class="flex h-10 w-10 items-center justify-center rounded-full text-[var(--color-text-muted)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-accent)] active:scale-95"
      :title="isDark ? '切换浅色主题' : '切换深色主题'"
      @click="toggleTheme"
    >
      <Sun v-if="!isDark" :size="16" />
      <Moon v-else :size="16" />
    </button>
  </nav>
</template>
