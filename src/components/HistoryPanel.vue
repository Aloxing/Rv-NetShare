<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import {
  Check,
  ChevronDown,
  Clock3,
  Download,
  Globe,
  Inbox,
  Network,
  Search,
  Trash2,
  Users,
  X,
  Zap,
} from '@lucide/vue';
import { clearHistory, removeHistory, useAppState } from '../composables/useAppState';
import { formatBytes, formatTimestamp } from '../utils/format';
import type { AccessRecord } from '../types';
import FilterSelect from './FilterSelect.vue';

const state = useAppState();

type RecordKind = 'share' | 'site' | 'receive' | 'fast' | 'unknown';

const keyword = ref('');
const kindFilter = ref<RecordKind | 'all'>('all');
const statusFilter = ref<'all' | 'success' | 'failed'>('all');
const timeFilter = ref<'all' | 'today' | '7d' | '30d'>('all');
const CARD_PAGE_SIZE = 20;
const currentPage = ref(1);
/** Keys of the resource cards whose visitor list is expanded. */
const openCards = ref<string[]>([]);

const kindOptions = [
  { value: 'all' as const, label: '全部类型' },
  { value: 'share' as const, label: '分享' },
  { value: 'site' as const, label: '站点' },
  { value: 'receive' as const, label: '接收' },
  { value: 'fast' as const, label: '高速' },
  { value: 'unknown' as const, label: '其他' },
];
const statusOptions = [
  { value: 'all' as const, label: '全部状态' },
  { value: 'success' as const, label: '成功' },
  { value: 'failed' as const, label: '失败' },
];
const timeOptions = [
  { value: 'all' as const, label: '全部时间' },
  { value: 'today' as const, label: '今天' },
  { value: '7d' as const, label: '近 7 天' },
  { value: '30d' as const, label: '近 30 天' },
];

function recordKind(item: AccessRecord): RecordKind {
  if (item.kind === 'fast') return 'fast';
  if (item.kind === 'receive') return 'receive';
  if (item.kind === 'site') return 'site';
  if (item.kind === 'share') return 'share';
  if (state.sites.some((site) => site.id === item.share_id)) return 'site';
  const share = state.shares.find((share) => share.id === item.share_id);
  return share ? 'share' : 'unknown';
}

/** UUID number of the resource this record belongs to ('' when it is gone). */
function cardNumber(item: AccessRecord): string {
  const site = state.sites.find((site) => site.id === item.share_id);
  if (site) return site.number;
  const share = state.shares.find((share) => share.id === item.share_id);
  return share ? share.number : '';
}

function resourceName(item: AccessRecord): string {
  const site = state.sites.find((site) => site.id === item.share_id);
  if (site) return site.name;
  const share = state.shares.find((share) => share.id === item.share_id);
  if (share) return share.name;
  return item.share_name;
}

function kindLabel(kind: RecordKind) {
  return { share: '分享', site: '站点', receive: '接收', fast: '高速', unknown: '其他' }[kind];
}

function kindClass(kind: RecordKind) {
  if (kind === 'share') return 'bg-[var(--color-icon-accent-soft)] text-[var(--color-icon-accent)]';
  if (kind === 'site') return 'bg-[var(--color-icon-warning-soft)] text-[var(--color-icon-warning)]';
  if (kind === 'receive') return 'bg-[var(--color-success-soft)] text-[var(--color-success)]';
  if (kind === 'fast') return 'bg-[var(--color-success-soft)] text-[var(--color-success)]';
  return 'bg-[var(--color-bg-hover)] text-[var(--color-text-muted)]';
}

function iconFor(kind: RecordKind) {
  if (kind === 'share') return Network;
  if (kind === 'site') return Globe;
  if (kind === 'receive') return Inbox;
  if (kind === 'fast') return Zap;
  return Clock3;
}

function dateKey(ts: number) {
  const d = new Date(ts * 1000);
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${d.getFullYear()}-${mm}-${dd}`;
}

function isToday(ts: number) {
  return dateKey(ts) === dateKey(Date.now() / 1000);
}

const filtered = computed(() => {
  const q = keyword.value.trim().toLowerCase();
  const now = Date.now() / 1000;
  return state.history.filter((item) => {
    if (kindFilter.value !== 'all' && recordKind(item) !== kindFilter.value) return false;
    if (statusFilter.value !== 'all' && item.status !== statusFilter.value) return false;
    if (timeFilter.value === 'today' && !isToday(item.timestamp)) return false;
    if (timeFilter.value === '7d' && item.timestamp < now - 7 * 86400) return false;
    if (timeFilter.value === '30d' && item.timestamp < now - 30 * 86400) return false;
    if (!q) return true;
    const haystack = [
      item.share_name,
      resourceName(item),
      item.path,
      item.peer,
      item.user_agent ?? '',
      cardNumber(item),
      '#' + cardNumber(item),
    ];
    return haystack.some((value) => value.toLowerCase().includes(q));
  });
});

interface ResourceCard {
  key: string;
  kind: RecordKind;
  number: string;
  name: string;
  count: number;
  bytes: number;
  peers: number;
  lastTs: number;
  items: AccessRecord[];
}

/** One card per resource: no new card for every single access. */
const cards = computed<ResourceCard[]>(() => {
  const byKey = new Map<string, ResourceCard>();
  for (const item of filtered.value) {
    const key = item.share_id || item.id;
    let card = byKey.get(key);
    if (!card) {
      const kind = recordKind(item);
      card = {
        key,
        kind,
        number: cardNumber(item),
        name: resourceName(item),
        count: 0,
        bytes: 0,
        peers: 0,
        lastTs: 0,
        items: [],
      };
      byKey.set(key, card);
    }
    card.count += 1;
    card.bytes += item.bytes;
    card.lastTs = Math.max(card.lastTs, item.timestamp);
    card.items.push(item);
  }
  for (const card of byKey.values()) {
    card.peers = new Set(card.items.map((item) => item.peer || '未知')).size;
    card.items.sort((a, b) => b.timestamp - a.timestamp);
  }
  return [...byKey.values()].sort((a, b) => b.lastTs - a.lastTs);
});

const pagedCards = computed(() =>
  cards.value.slice(
    (currentPage.value - 1) * CARD_PAGE_SIZE,
    currentPage.value * CARD_PAGE_SIZE,
  ),
);

const pageCount = computed(() => Math.max(1, Math.ceil(cards.value.length / CARD_PAGE_SIZE)));

const filteredBytes = computed(() =>
  filtered.value.reduce((sum, item) => sum + item.bytes, 0),
);

const uniquePeers = computed(
  () => new Set(filtered.value.map((item) => item.peer || '未知')).size,
);

const successCount = computed(
  () => filtered.value.filter((item) => item.status === 'success').length,
);

const hasFilters = computed(
  () =>
    keyword.value.trim() !== '' ||
    kindFilter.value !== 'all' ||
    statusFilter.value !== 'all' ||
    timeFilter.value !== 'all',
);

watch([keyword, kindFilter, statusFilter, timeFilter], () => {
  currentPage.value = 1;
});

watch(cards, () => {
  if (currentPage.value > pageCount.value) currentPage.value = pageCount.value;
});

function isOpen(key: string) {
  return openCards.value.includes(key);
}

function toggleCard(key: string) {
  openCards.value = isOpen(key)
    ? openCards.value.filter((item) => item !== key)
    : [...openCards.value, key];
}

const allOpen = computed(
  () => cards.value.length > 0 && cards.value.every((card) => isOpen(card.key)),
);

function toggleAll() {
  openCards.value = allOpen.value ? [] : cards.value.map((card) => card.key);
}

function resetFilters() {
  keyword.value = '';
  kindFilter.value = 'all';
  statusFilter.value = 'all';
  timeFilter.value = 'all';
}

async function onClear() {
  if (!confirm('确定清空所有下载记录？此操作不可撤销。')) return;
  openCards.value = [];
  await clearHistory();
}

async function onRemove(item: AccessRecord) {
  await removeHistory(item.id);
}
</script>

<template>
  <section class="flex h-full flex-col overflow-hidden">
    <div class="flex h-14 shrink-0 items-center justify-between border-b border-[var(--color-border-soft)] bg-[var(--color-bg-elevated)] px-5">
      <div class="flex items-center gap-2.5">
        <Clock3 :size="15" class="text-[var(--color-icon-accent)]" />
        <span class="text-[13px] font-semibold">记录</span>
        <span class="rounded-full bg-[var(--color-bg-hover)] px-2 py-0.5 text-[10.5px] font-semibold tabular-nums text-[var(--color-text-muted)]" title="访问次数">{{ state.history.length }} 次</span>
        <span class="rounded-full bg-[var(--color-bg-hover)] px-2 py-0.5 text-[10.5px] font-semibold tabular-nums text-[var(--color-text-muted)]" title="资源卡片数">{{ cards.length }} 张卡片</span>
      </div>
      <button
        class="rv-btn rv-btn-sm rv-btn-danger"
        :disabled="!state.history.length"
        @click="onClear"
      >
        <Trash2 :size="13" />
        清空
      </button>
    </div>

    <div class="flex shrink-0 flex-wrap items-center gap-2 border-b border-[var(--color-border-soft)] px-5 py-2.5">
      <div class="rv-input-wrap h-8 min-w-[180px] max-w-[420px] flex-1">
        <Search :size="13" class="shrink-0 text-[var(--color-text-subtle)]" />
        <input v-model="keyword" type="text" placeholder="搜索编号、资源、对端或路径" class="rv-input text-[12px]" />
        <button
          v-if="keyword"
          class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-[var(--color-text-subtle)] transition hover:bg-[var(--color-bg-hover)] hover:text-[var(--color-text)]"
          title="清空搜索"
          @click="keyword = ''"
        >
          <X :size="11" />
        </button>
      </div>
      <FilterSelect v-model="kindFilter" :options="kindOptions" />
      <FilterSelect v-model="statusFilter" :options="statusOptions" />
      <FilterSelect v-model="timeFilter" :options="timeOptions" />
      <button
        v-if="cards.length"
        class="rv-btn rv-btn-sm rv-btn-secondary"
        @click="toggleAll"
      >
        {{ allOpen ? '收起全部' : '展开全部' }}
      </button>
      <button
        v-if="hasFilters"
        class="rv-btn rv-btn-sm rv-btn-secondary"
        @click="resetFilters"
      >
        <X :size="12" />
        清除筛选
      </button>
    </div>

    <div class="flex shrink-0 flex-wrap items-center gap-x-5 gap-y-1 border-b border-[var(--color-border-soft)] px-5 py-2 text-[11px] text-[var(--color-text-muted)]">
      <span class="flex items-center gap-1.5">
        <Network :size="12" class="text-[var(--color-icon-accent)]" />
        资源
        <b class="font-mono tabular-nums text-[var(--color-text)]">{{ cards.length }}</b>
      </span>
      <span class="flex items-center gap-1.5">
        <Clock3 :size="12" class="text-[var(--color-icon-accent)]" />
        访问
        <b class="font-mono tabular-nums text-[var(--color-text)]">{{ filtered.length }}</b>
        <template v-if="filtered.length !== state.history.length">
          <span class="text-[var(--color-text-subtle)]">/ {{ state.history.length }}</span>
        </template>
      </span>
      <span class="flex items-center gap-1.5">
        <Download :size="12" class="text-[var(--color-icon-accent)]" />
        传输
        <b class="font-mono tabular-nums text-[var(--color-text)]">{{ formatBytes(filteredBytes) }}</b>
      </span>
      <span class="flex items-center gap-1.5">
        <Users :size="12" class="text-[var(--color-icon-accent)]" />
        对端
        <b class="font-mono tabular-nums text-[var(--color-text)]">{{ uniquePeers }}</b>
      </span>
      <span class="flex items-center gap-1.5">
        <Check :size="12" class="text-[var(--color-success)]" />
        成功
        <b class="font-mono tabular-nums text-[var(--color-text)]">{{ successCount }}</b>
      </span>
    </div>

    <div class="flex-1 overflow-auto p-5">
      <div v-if="pagedCards.length" class="flex flex-col gap-2">
        <div
          v-for="card in pagedCards"
          :key="card.key"
          class="rv-card overflow-hidden"
        >
          <button
            class="flex w-full flex-wrap items-center gap-3 px-4 py-3 text-left transition-colors hover:bg-[var(--color-bg-hover)]"
            :title="isOpen(card.key) ? '收起访问者' : '展开访问者'"
            @click="toggleCard(card.key)"
          >
            <span
              v-if="card.number"
              class="shrink-0 select-all break-all rounded-md bg-[var(--color-accent-soft)] px-2 py-1 font-mono text-[10px] font-semibold leading-relaxed tabular-nums text-[var(--color-accent)]"
            :title="card.number"
            >#{{ card.number }}</span>
            <span
              class="flex h-7 w-7 shrink-0 items-center justify-center rounded-md"
              :class="kindClass(card.kind)"
            >
              <component :is="iconFor(card.kind)" :size="14" />
            </span>

            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2">
                <span class="truncate text-[12.5px] font-semibold" :title="card.name">{{ card.name }}</span>
                <span class="shrink-0 rounded px-1.5 py-0.5 text-[9.5px] font-semibold" :class="kindClass(card.kind)">{{ kindLabel(card.kind) }}</span>
              </div>
              <div class="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-[10.5px] text-[var(--color-text-subtle)]">
                <span>访问 <b class="font-mono tabular-nums text-[var(--color-text)]">{{ card.count }}</b> 次</span>
                <span>·</span>
                <span>对端 <b class="font-mono tabular-nums text-[var(--color-text)]">{{ card.peers }}</b> 个</span>
                <span>·</span>
                <span>共 <b class="font-mono tabular-nums text-[var(--color-text)]">{{ formatBytes(card.bytes) }}</b></span>
              </div>
            </div>

            <div class="shrink-0 text-right">
              <div class="text-[9.5px] text-[var(--color-text-subtle)]">最近访问</div>
              <div class="font-mono text-[10.5px] text-[var(--color-text-muted)]">{{ formatTimestamp(card.lastTs) }}</div>
            </div>
            <ChevronDown
              :size="15"
              class="shrink-0 text-[var(--color-text-subtle)] transition-transform"
              :class="isOpen(card.key) ? 'rotate-180' : ''"
            />
          </button>

          <div v-if="isOpen(card.key)" class="border-t border-[var(--color-border-soft)] bg-[var(--color-bg-panel)]">
            <table class="w-full table-fixed text-[11.5px]">
              <colgroup>
                <col class="w-[22%]" />
                <col class="w-[30%]" />
                <col class="w-[12%]" />
                <col class="w-[11%]" />
                <col class="w-[21%]" />
                <col class="w-[4%]" />
              </colgroup>
              <thead>
                <tr class="text-[10px] uppercase tracking-[0.08em] text-[var(--color-text-subtle)]">
                  <th class="px-4 py-1.5 text-left font-medium">访问者</th>
                  <th class="px-4 py-1.5 text-left font-medium">文件 / 资源</th>
                  <th class="px-4 py-1.5 text-right font-medium">大小</th>
                  <th class="px-4 py-1.5 text-left font-medium">状态</th>
                  <th class="px-4 py-1.5 text-left font-medium">时间</th>
                  <th class="px-4 py-1.5"></th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="item in card.items"
                  :key="item.id"
                  class="border-t border-[var(--color-border-soft)] transition-colors hover:bg-[var(--color-bg-hover)]"
                >
                  <td class="px-4 py-2 align-middle font-mono text-[10.5px] text-[var(--color-text-muted)]" :title="item.user_agent || '未知设备'">
                    {{ item.peer || '未知' }}
                  </td>
                  <td class="px-4 py-2 align-middle">
                    <div class="truncate" :title="item.path">{{ item.share_name }}</div>
                    <div v-if="item.user_agent" class="truncate font-mono text-[9.5px] text-[var(--color-text-subtle)]" :title="item.user_agent">{{ item.user_agent }}</div>
                  </td>
                  <td class="px-4 py-2 text-right align-middle font-mono tabular-nums">{{ formatBytes(item.bytes) }}</td>
                  <td class="px-4 py-2 align-middle">
                    <span
                      class="inline-flex items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-medium"
                      :class="item.status === 'success' ? 'bg-[var(--color-success-soft)] text-[var(--color-success)]' : 'bg-[var(--color-danger-soft)] text-[var(--color-danger)]'"
                    >
                      {{ item.status === 'success' ? '成功' : '失败' }}
                    </span>
                  </td>
                  <td class="px-4 py-2 align-middle font-mono text-[10.5px] text-[var(--color-text-muted)]">{{ formatTimestamp(item.timestamp) }}</td>
                  <td class="px-2 py-2 text-right align-middle">
                    <button
                      class="rv-icon-btn rv-icon-btn-sm rv-icon-btn-danger"
                      title="删除这条访问"
                      @click.stop="onRemove(item)"
                    >
                      <Trash2 :size="12" />
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </div>

      <div v-else class="flex flex-col items-center justify-center py-24 text-center">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl border border-dashed border-[var(--color-border-strong)] bg-[var(--color-bg-elevated)] text-[var(--color-text-subtle)]">
          <Clock3 :size="22" />
        </div>
        <div class="mt-4 text-[13px] font-semibold">{{ state.history.length ? '没有符合条件的记录' : '暂无访问记录' }}</div>
        <button
          v-if="hasFilters"
          class="mt-3 rv-btn rv-btn-sm rv-btn-secondary"
          @click="resetFilters"
        >
          <X :size="12" />
          清除筛选
        </button>
      </div>

      <div v-if="cards.length > CARD_PAGE_SIZE || currentPage > 1" class="mt-3 flex items-center justify-between text-[11.5px] text-[var(--color-text-muted)]">
        <span>共 {{ cards.length }} 张卡片 · 每张记录多次访问</span>
        <div class="flex items-center gap-2">
          <button
            class="rv-btn rv-btn-sm rv-btn-secondary"
            :disabled="currentPage <= 1"
            @click="currentPage--"
          >
            上一页
          </button>
          <span class="tabular-nums">{{ currentPage }} / {{ pageCount }}</span>
          <button
            class="rv-btn rv-btn-sm rv-btn-secondary"
            :disabled="currentPage >= pageCount"
            @click="currentPage++"
          >
            下一页
          </button>
        </div>
      </div>
    </div>
  </section>
</template>
