<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, ref, useId, watch } from "vue";
import { readInstanceConversation } from "../libs/ipc";
import { useContinuousList } from "../libs/useContinuousList";
import type { InstanceSessionRow, InstanceTraceEvent, InstanceTraceKind } from "../types";
import BaButton from "./BaButton.vue";
import BaDialog from "./BaDialog.vue";

const MarkdownPreview = defineAsyncComponent(() => import("./MarkdownPreview.vue"));

type TraceEvent = InstanceTraceEvent;

type TabId = "overview" | "preview" | "raw";
type LaneId = "input" | "model" | "tools" | "lifecycle" | "other";

interface LaneItem {
  ev: TraceEvent;
  pos: number;
  at: number;
}

interface Lane {
  id: LaneId;
  label: string;
  items: LaneItem[];
}

const props = defineProps<{ id: string; session: InstanceSessionRow }>();

const KIND_ORDER: InstanceTraceKind[] = ["user", "context", "system", "assistant", "toolCall", "toolResult", "lifecycle"];
const KIND_META: Record<string, { label: string; lane: LaneId }> = {
  user: { label: "用户输入", lane: "input" },
  context: { label: "上下文", lane: "input" },
  system: { label: "系统提示", lane: "input" },
  assistant: { label: "模型回复", lane: "model" },
  toolCall: { label: "工具调用", lane: "tools" },
  toolResult: { label: "工具结果", lane: "tools" },
  lifecycle: { label: "生命周期", lane: "lifecycle" },
};
const BASE_LANES: { id: LaneId; label: string }[] = [
  { id: "input", label: "输入" },
  { id: "model", label: "模型" },
  { id: "tools", label: "工具" },
  { id: "lifecycle", label: "生命周期" },
];
const TABS: { id: TabId; label: string }[] = [
  { id: "overview", label: "概述" },
  { id: "preview", label: "预览" },
  { id: "raw", label: "原始内容" },
];

const uid = useId();
const panelId = `${uid}-panel`;
function tabId(id: TabId) {
  return `${uid}-tab-${id}`;
}

const traceQuery = ref("");
const traceKinds = ref<InstanceTraceKind[]>([]);
const dshDefaultKinds = KIND_ORDER.filter((kind) => kind !== "lifecycle");
const dialogueKinds: InstanceTraceKind[] = ["user", "assistant"];
const isDshDefault = computed(() => matchesKinds(dshDefaultKinds));
const onlyDialogue = computed(() => matchesKinds(dialogueKinds));
const draftQuery = ref("");
const selectedPos = ref<number | null>(null);
const detailOpen = ref(false);
const tab = ref<TabId>("overview");
const copyState = ref("");
const listEl = ref<HTMLOListElement | null>(null);
const lanesEl = ref<HTMLDivElement | null>(null);
const tabsEl = ref<HTMLDivElement | null>(null);
let copyTimer: ReturnType<typeof setTimeout> | undefined;
let copyAttempt = 0;

// ── 数据加载 ────────────────────────────────────────────────────────────────

const { items: events, total, loading, loaded, error, hasMore, setSentinel, reset, load } = useContinuousList(async (offset) => {
  const result = await readInstanceConversation(props.id, props.session.id, offset, traceQuery.value, traceKinds.value);
  return { ...result, items: result.events };
});

function restart() {
  closeDetail();
  selectedPos.value = null;
  void reset();
}

function resetSession() {
  traceQuery.value = "";
  traceKinds.value = [];
  draftQuery.value = "";
  tab.value = "overview";
  selectedPos.value = null;
  restart();
}

watch(
  () => [props.id, props.session.id],
  () => resetSession(),
  { immediate: true },
);

onBeforeUnmount(() => {
  copyAttempt++;
  clearTimeout(copyTimer);
});

function applySearch() {
  traceQuery.value = draftQuery.value.trim();
  restart();
}

function clearFilters() {
  draftQuery.value = "";
  traceQuery.value = "";
  traceKinds.value = [];
  restart();
}

function matchesKinds(kinds: InstanceTraceKind[]) {
  return kinds.length === traceKinds.value.length && kinds.every((kind) => traceKinds.value.includes(kind));
}

function setKinds(kinds: InstanceTraceKind[]) {
  if (matchesKinds(kinds)) return;
  traceKinds.value = kinds;
  restart();
}

function toggleKind(kind: InstanceTraceKind) {
  setKinds(traceKinds.value.includes(kind)
    ? traceKinds.value.filter((selected) => selected !== kind)
    : KIND_ORDER.filter((item) => item === kind || traceKinds.value.includes(item)));
}

// ── 派生数据 ────────────────────────────────────────────────────────────────

// 限制概览标记的密度，完整的已载入事件仍保留在列表。
const laneWindow = computed(() => events.value.slice(-60));
const filterActive = computed(() => !!traceQuery.value || traceKinds.value.length > 0);
const selected = computed<TraceEvent | undefined>(() => {
  const pos = selectedPos.value;
  return pos === null ? undefined : events.value[pos];
});

const lanes = computed<Lane[]>(() => {
  const list = laneWindow.value;
  const count = list.length;
  const result: Lane[] = BASE_LANES.map((lane) => ({ ...lane, items: [] }));
  const other: Lane = { id: "other", label: "其他", items: [] };
  const start = events.value.length - count;
  list.forEach((ev, pos) => {
    const laneId = metaOf(ev.kind).lane;
    const target = laneId === "other" ? other : result.find((lane) => lane.id === laneId);
    if (!target) return;
    target.items.push({ ev, pos: start + pos, at: count <= 1 ? 0.5 : pos / (count - 1) });
  });
  return other.items.length ? [...result, other] : result;
});

function validTime(ms: number | null | undefined): ms is number {
  return typeof ms === "number" && Number.isFinite(ms) && ms > 0 && ms <= 8.64e15;
}

function hasDuration(ev: TraceEvent): boolean {
  return typeof ev.durationMs === "number" && Number.isFinite(ev.durationMs);
}

function hasFirstToken(ev: TraceEvent): boolean {
  return typeof ev.firstTokenMs === "number" && Number.isFinite(ev.firstTokenMs);
}

/** assistant 行的 durationMs 是从步骤开始到结算的历时，不是纯模型耗时。 */
function durationLabel(ev: TraceEvent) {
  if (ev.kind === "assistant") return "步骤开始至结算";
  if (ev.kind === "toolCall" || ev.kind === "toolResult") return "耗时";
  return "耗时";
}

const timeBounds = computed(() => {
  const list = laneWindow.value;
  let min = Infinity;
  let max = -Infinity;
  let count = 0;
  for (const ev of list) {
    if (!validTime(ev.time)) continue;
    count++;
    if (ev.time < min) min = ev.time;
    if (ev.time > max) max = ev.time;
  }
  if (!count) return null;
  return { min, max, count, total: list.length };
});

const durationCount = computed(() => laneWindow.value.filter(hasDuration).length);

const rawView = computed(() => {
  const ev = selected.value;
  if (!ev) return { text: "", pretty: false, truncated: false };
  const raw = ev.raw ?? "";
  if (ev.rawTruncated) return { text: raw, pretty: false, truncated: true };
  if (!raw.trim()) return { text: raw, pretty: false, truncated: false };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (parsed !== null && typeof parsed === "object") {
      return { text: JSON.stringify(parsed, null, 2), pretty: true, truncated: false };
    }
  } catch {
    // 不是完整 JSON：按原文展示。
  }
  return { text: raw, pretty: false, truncated: false };
});

// ── 文案与格式化 ────────────────────────────────────────────────────────────

function metaOf(kind: string) {
  return KIND_META[kind] ?? { label: kind || "未知", lane: "other" as LaneId };
}

function kindLabel(kind: string) {
  return metaOf(kind).label;
}

function sourceOf(ev: TraceEvent) {
  return ev.source || ev.label || ev.eventType || kindLabel(ev.kind);
}

function statusText(status: string | null | undefined) {
  if (!status) return "";
  const known: Record<string, string> = { error: "错误", completed: "完成", interrupted: "已中断" };
  return known[status] ?? status;
}

function statusClass(status: string | null | undefined) {
  if (status === "error") return "is-error";
  if (status === "interrupted") return "is-warn";
  if (status === "completed") return "is-ok";
  return "";
}

const pad = (value: number, length = 2) => String(value).padStart(length, "0");

function fmtClock(ms: number | null | undefined) {
  if (!validTime(ms)) return "—";
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

const dateFormat = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium" });

function fullTime(ms: number | null | undefined) {
  if (!validTime(ms)) return "—";
  const d = new Date(ms);
  return `${dateFormat.format(ms)} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

function fmtDuration(ms: number | null | undefined) {
  if (typeof ms !== "number" || !Number.isFinite(ms)) return "—";
  if (ms < 0) return `${ms} ms`;
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60000) return `${(ms / 1000).toFixed(ms < 10000 ? 2 : 1)} s`;
  return `${Math.floor(ms / 60000)} 分 ${((ms % 60000) / 1000).toFixed(1)} 秒`;
}

function fmtTokens(value: number | null | undefined) {
  if (typeof value !== "number" || !Number.isFinite(value)) return "—";
  return Math.round(value).toLocaleString("zh-CN");
}

function snippet(text: string | null | undefined, max = 160) {
  const flat = (text ?? "").replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max)}…` : flat;
}

function markerAria(ev: TraceEvent) {
  const parts = [kindLabel(ev.kind), sourceOf(ev), `第 ${ev.index} 号事件`];
  if (validTime(ev.time)) parts.push(fmtClock(ev.time));
  if (hasDuration(ev)) parts.push(`${durationLabel(ev)} ${fmtDuration(ev.durationMs)}`);
  if (hasFirstToken(ev)) parts.push(`首 Token 延迟 ${fmtDuration(ev.firstTokenMs)}`);
  return parts.join("，");
}

function rowAria(ev: TraceEvent) {
  const parts = [`第 ${ev.index} 号事件`, kindLabel(ev.kind), sourceOf(ev)];
  if (ev.seq != null) parts.push(`seq ${ev.seq}`);
  if (ev.turn != null) parts.push(`turn ${ev.turn}${ev.step != null ? ` step ${ev.step}` : ""}`);
  if (validTime(ev.time)) parts.push(fmtClock(ev.time));
  if (hasDuration(ev)) parts.push(`${durationLabel(ev)} ${fmtDuration(ev.durationMs)}`);
  if (hasFirstToken(ev)) parts.push(`首 Token 延迟 ${fmtDuration(ev.firstTokenMs)}`);
  if (ev.tokenCount != null) parts.push(`输出 Token ${fmtTokens(ev.tokenCount)}`);
  if (ev.shadowed) parts.push("已遮蔽");
  if (ev.status) parts.push(`状态 ${statusText(ev.status)}`);
  const text = snippet(ev.content, 60);
  if (text) parts.push(text);
  return parts.join("，");
}

function markerTabindex(lane: Lane, pos: number) {
  const selectedInLane = lane.items.find((item) => item.pos === selectedPos.value);
  const target = selectedInLane ? selectedInLane.pos : lane.items[0]?.pos;
  return target === pos ? 0 : -1;
}

// ── 选择与键盘导航 ──────────────────────────────────────────────────────────

function selectEvent(pos: number, event: MouseEvent) {
  if (pos < 0 || pos >= events.value.length) return;
  selectedPos.value = pos;
  tab.value = "overview";
  (event.currentTarget as HTMLButtonElement).focus({ preventScroll: true });
  detailOpen.value = true;
}

function closeDetail() {
  detailOpen.value = false;
  copyAttempt++;
  clearTimeout(copyTimer);
  copyState.value = "";
}

function onRowKeydown(event: KeyboardEvent, pos: number) {
  const count = events.value.length;
  let next = -1;
  if (event.key === "ArrowDown") next = Math.min(count - 1, pos + 1);
  else if (event.key === "ArrowUp") next = Math.max(0, pos - 1);
  else if (event.key === "Home") next = 0;
  else if (event.key === "End") next = count - 1;
  if (next < 0) return;
  event.preventDefault();
  if (next === pos) return;
  selectedPos.value = next;
  void nextTick(() => {
    listEl.value?.querySelector<HTMLElement>(`[data-pos="${next}"]`)?.focus();
  });
}

function onLaneKeydown(event: KeyboardEvent, lane: Lane, indexInLane: number) {
  const items = lane.items;
  let nextIndex = -1;
  if (event.key === "ArrowRight" || event.key === "ArrowDown") nextIndex = Math.min(items.length - 1, indexInLane + 1);
  else if (event.key === "ArrowLeft" || event.key === "ArrowUp") nextIndex = Math.max(0, indexInLane - 1);
  else if (event.key === "Home") nextIndex = 0;
  else if (event.key === "End") nextIndex = items.length - 1;
  if (nextIndex < 0) return;
  event.preventDefault();
  const pos = items[nextIndex].pos;
  selectedPos.value = pos;
  void nextTick(() => {
    lanesEl.value?.querySelector<HTMLElement>(`.lane[data-lane="${lane.id}"] [data-pos="${pos}"]`)?.focus();
  });
}

function onTabKeydown(event: KeyboardEvent, index: number) {
  let next = -1;
  if (event.key === "ArrowRight") next = (index + 1) % TABS.length;
  else if (event.key === "ArrowLeft") next = (index - 1 + TABS.length) % TABS.length;
  else if (event.key === "Home") next = 0;
  else if (event.key === "End") next = TABS.length - 1;
  if (next < 0) return;
  event.preventDefault();
  tab.value = TABS[next].id;
  void nextTick(() => {
    tabsEl.value?.querySelector<HTMLElement>(`[data-tab="${TABS[next].id}"]`)?.focus();
  });
}

async function copyRaw() {
  const ev = selected.value;
  if (!ev) return;
  const attempt = ++copyAttempt;
  clearTimeout(copyTimer);
  let message: string;
  try {
    if (!navigator.clipboard?.writeText) throw new Error("clipboard unavailable");
    await navigator.clipboard.writeText(ev.raw ?? "");
    message = "已复制原始内容";
  } catch {
    message = "当前环境无法写入剪贴板，请手动选择文本复制";
  }
  if (attempt !== copyAttempt) return;
  copyState.value = message;
  copyTimer = setTimeout(() => {
    copyState.value = "";
  }, 3000);
}
</script>

<template>
  <div class="trace">
    <section class="console" aria-label="会话轨迹">
      <header class="trace-heading">
        <h5 class="ba-heading">会话轨迹</h5>
        <span v-if="loaded" class="dshl-tag">{{ filterActive ? '匹配' : '共' }} {{ total }} 条事件</span>
      </header>
      <form class="console-toolbar" role="search" @submit.prevent="applySearch">
        <label class="search-field">
          <span class="sr-only">搜索整段会话的事件</span>
          <input
            v-model="draftQuery"
            type="search"
            name="trace-search"
            maxlength="200"
            autocomplete="off"
            spellcheck="false"
            placeholder="搜索整段会话的事件内容、来源或类型…"
          />
        </label>
        <BaButton type="submit" size="sm" angle="0">搜索</BaButton>
        <BaButton
          v-if="draftQuery || filterActive"
          type="button"
          size="sm" variant="outline" angle="0"
          @click="clearFilters"
        >
          清除
        </BaButton>
        <BaButton size="sm" variant="outline" angle="0" @click="restart">刷新</BaButton>
      </form>
      <fieldset class="kind-filter" :aria-describedby="`${uid}-kind-help`">
        <legend>事件类型</legend>
        <div class="kind-options">
          <div class="kind-presets" role="group" aria-label="筛选预设">
            <button type="button" data-preset="all" :aria-pressed="!traceKinds.length" @click="setKinds([])">全部类型</button>
            <button type="button" data-preset="dsh-default" :aria-pressed="isDshDefault" title="仅隐藏生命周期事件" @click="setKinds(dshDefaultKinds)">DSH 默认</button>
            <button type="button" data-preset="conversation" :aria-pressed="onlyDialogue" @click="setKinds(dialogueKinds)">仅看对话</button>
          </div>
          <div class="kind-chips" role="group" aria-label="自定义类型">
            <button
              v-for="kind in KIND_ORDER"
              :key="kind"
              type="button"
              class="kind-chip"
              :data-kind="kind"
              :aria-pressed="traceKinds.includes(kind)"
              @click="toggleKind(kind)"
            >{{ KIND_META[kind].label }}</button>
          </div>
        </div>
        <p :id="`${uid}-kind-help`" class="kind-hint">类型可多选，即时生效。未选类型时显示全部；关键词可与类型叠加。</p>
      </fieldset>
      <p class="console-hint">
        搜索覆盖整个会话。向下滚动自动加载；点击标记或事件查看详情。
      </p>

      <template v-if="events.length">
        <div ref="lanesEl" class="lanes" aria-label="事件泳道：按事件顺序定位">
          <div
            v-for="lane in lanes"
            :key="lane.id"
            class="lane"
            :data-lane="lane.id"
            :class="{ 'is-empty': !lane.items.length }"
          >
            <span class="lane-label">{{ lane.label }}<b>{{ lane.items.length }}</b></span>
            <div class="lane-track" role="group" :aria-label="`${lane.label}泳道，${lane.items.length} 个事件`">
              <button
                v-for="(item, itemIndex) in lane.items"
                :key="item.ev.index"
                type="button"
                class="lane-mark"
                :class="{ selected: item.pos === selectedPos }"
                :data-kind="item.ev.kind"
                :data-pos="item.pos"
                :style="{ '--at': item.at }"
                :tabindex="markerTabindex(lane, item.pos)"
                 :aria-label="markerAria(item.ev)"
                 aria-haspopup="dialog"
                :title="`#${item.ev.index} ${sourceOf(item.ev)} · ${kindLabel(item.ev.kind)}`"
                @click="selectEvent(item.pos, $event)"
                @keydown="onLaneKeydown($event, lane, itemIndex)"
              >
                <span class="mark-pill"></span>
              </button>
              <span v-if="!lane.items.length" class="lane-none">—</span>
            </div>
          </div>
          <p class="lane-summary">
            <span>{{ events.length > laneWindow.length ? `最近载入的 ${laneWindow.length} 条` : `已载入的 ${laneWindow.length} 条` }}</span>
            <span v-if="timeBounds">
              时间 {{ fmtClock(timeBounds.min) }} – {{ fmtClock(timeBounds.max) }}
              <template v-if="timeBounds.count < timeBounds.total">（{{ timeBounds.count }}/{{ timeBounds.total }} 项带时间）</template>
            </span>
            <span v-if="durationCount">带耗时记录 {{ durationCount }} 项</span>
            <span>按事件顺序定位，不按时间间隔缩放</span>
          </p>
        </div>

        <div class="list-pane">
          <div class="list-head">
            <strong>事件记录</strong>
            <span>按发生顺序</span>
          </div>
          <ol ref="listEl" class="ev-list" aria-label="事件列表">
            <li v-for="(ev, pos) in events" :key="`${ev.index}:${pos}`">
              <button
                type="button"
                class="ev-row"
                :data-kind="ev.kind"
                :data-pos="pos"
                 :aria-current="pos === selectedPos ? 'true' : undefined"
                 aria-haspopup="dialog"
                :aria-label="rowAria(ev)"
                @click="selectEvent(pos, $event)"
                @keydown="onRowKeydown($event, pos)"
              >
                <span class="ev-kind">{{ kindLabel(ev.kind) }}</span>
                <span class="ev-main">
                  <span class="ev-title">
                    <strong class="ev-source">{{ sourceOf(ev) }}</strong>
                    <span v-if="ev.label && ev.label !== ev.source" class="ev-label">{{ ev.label }}</span>
                    <code
                      v-if="ev.eventType && ev.eventType !== ev.source && ev.eventType !== ev.label && ev.eventType !== kindLabel(ev.kind)"
                      class="ev-type"
                    >{{ ev.eventType }}</code>
                  </span>
                  <span class="ev-snippet">{{ snippet(ev.content) || "（无文本内容）" }}</span>
                </span>
                <span class="ev-meta">
                  <span v-if="ev.seq != null">seq {{ ev.seq }}</span>
                  <span v-if="ev.turn != null">T{{ ev.turn }}<template v-if="ev.step != null">·S{{ ev.step }}</template></span>
                  <span v-if="validTime(ev.time)">{{ fmtClock(ev.time) }}</span>
                  <span v-if="ev.durationMs != null">{{ ev.kind === 'assistant' ? '结算 ' : '' }}{{ fmtDuration(ev.durationMs) }}</span>
                  <span v-if="ev.firstTokenMs != null">首 Token {{ fmtDuration(ev.firstTokenMs) }}</span>
                  <span v-if="ev.tokenCount != null">{{ fmtTokens(ev.tokenCount) }} tok</span>
                  <span v-if="ev.shadowed" class="flag">已遮蔽</span>
                  <span v-if="ev.status" class="flag" :class="statusClass(ev.status)">{{ statusText(ev.status) }}</span>
                </span>
              </button>
            </li>
          </ol>
        </div>
        <div :ref="setSentinel" class="trace-more">
          <span role="status">已载入 {{ events.length }} / {{ total }} 条<span v-if="!hasMore"> · 已到底</span></span>
          <BaButton v-if="hasMore && !error" variant="outline" size="sm" :disabled="loading" @click="load">继续加载</BaButton>
        </div>
      </template>
      <div v-else-if="loaded" class="console-state">
        <p>{{ filterActive ? "没有匹配到事件。" : "该会话没有事件记录。" }}</p>
        <BaButton v-if="filterActive" variant="outline" size="sm" @click="clearFilters">清除搜索与筛选</BaButton>
      </div>
      <p v-if="loading" class="console-loading" role="status">正在读取会话事件…</p>
      <div v-if="error" class="console-error">
        <p role="alert">{{ error }}</p>
        <BaButton variant="outline" size="sm" @click="load">重试</BaButton>
      </div>
    </section>

    <BaDialog class="trace-dialog" :open="detailOpen" title="事件详情" wide @close="closeDetail">
      <template v-if="selected && detailOpen">
        <div class="detail-head" :data-kind="selected.kind">
          <span class="kchip" :data-kind="selected.kind">{{ kindLabel(selected.kind) }}</span>
          <strong class="detail-title">{{ sourceOf(selected) }}</strong>
          <span class="detail-idx">#{{ selected.index }}</span>
        </div>
        <div ref="tabsEl" class="tabs" role="tablist" aria-label="事件详情视图">
          <button
            v-for="(t, i) in TABS"
            :id="tabId(t.id)"
            :key="t.id"
            type="button"
            class="tab"
            role="tab"
            :data-tab="t.id"
            :aria-selected="tab === t.id ? 'true' : 'false'"
            :aria-controls="panelId"
            :tabindex="tab === t.id ? 0 : -1"
            @click="tab = t.id"
            @keydown="onTabKeydown($event, i)"
          >
            {{ t.label }}
          </button>
        </div>
        <div class="detail-panel" role="tabpanel" :id="panelId" :aria-labelledby="tabId(tab)" tabindex="0">
          <div v-if="tab === 'overview'" class="pane">
            <dl class="facts">
              <div>
                <dt>分类 kind</dt>
                <dd><span class="kchip" :data-kind="selected.kind">{{ kindLabel(selected.kind) }}</span> <code class="mono">{{ selected.kind }}</code></dd>
              </div>
              <div><dt>事件名 eventType</dt><dd><code class="mono">{{ selected.eventType || "—" }}</code></dd></div>
              <div><dt>来源 source</dt><dd>{{ selected.source || "—" }}</dd></div>
              <div v-if="selected.label"><dt>标签 label</dt><dd>{{ selected.label }}</dd></div>
              <div><dt>事件索引</dt><dd class="mono">{{ selected.index }}</dd></div>
              <div><dt>seq</dt><dd class="mono">{{ selected.seq ?? "—" }}</dd></div>
              <div><dt>turn / step</dt><dd class="mono">{{ selected.turn ?? "—" }} / {{ selected.step ?? "—" }}</dd></div>
              <div>
                <dt>时间</dt>
                <dd class="mono">{{ fullTime(selected.time) }}</dd>
              </div>
              <div v-if="selected.durationMs != null">
                <dt>{{ durationLabel(selected) }}</dt>
                <dd>
                  <span class="mono">{{ fmtDuration(selected.durationMs) }}</span><span v-if="Number.isFinite(selected.durationMs)" class="mono muted">（{{ selected.durationMs }} ms）</span>
                  <span v-if="selected.kind === 'assistant'" class="fact-note">步骤开始至结算的历时，不是纯模型服务延迟。</span>
                </dd>
              </div>
              <div v-if="selected.firstTokenMs != null">
                <dt>首 Token 延迟</dt>
                <dd>
                  <span class="mono">{{ fmtDuration(selected.firstTokenMs) }}</span><span v-if="Number.isFinite(selected.firstTokenMs)" class="mono muted">（{{ selected.firstTokenMs }} ms）</span>
                  <span class="fact-note">距 step/start，来自已记录的流。</span>
                </dd>
              </div>
              <div v-if="selected.tokenCount != null">
                <dt>输出 Token</dt>
                <dd class="mono">{{ fmtTokens(selected.tokenCount) }}</dd>
              </div>
              <div v-if="selected.status">
                <dt>状态</dt>
                <dd><span class="flag" :class="statusClass(selected.status)">{{ statusText(selected.status) }}</span><code v-if="statusText(selected.status) !== selected.status" class="mono muted"> {{ selected.status }}</code></dd>
              </div>
              <div><dt>遮蔽</dt><dd>{{ selected.shadowed ? "是（shadowed）" : "否" }}</dd></div>
            </dl>
            <p v-if="selected.contentTruncated" class="detail-note">此事件的文本内容在读取时已截断。</p>
            <p v-if="selected.rawTruncated" class="detail-note">此事件的原始内容在读取时已截断。</p>
          </div>

          <div v-else-if="tab === 'preview'" class="pane">
            <p v-if="selected.contentTruncated" class="detail-note">预览内容已截断。</p>
            <div v-if="selected.content" class="content-pre">
              <MarkdownPreview :text="selected.content" />
            </div>
            <p v-else class="detail-empty">该事件没有文本内容。</p>
          </div>

          <div v-else class="pane">
            <p v-if="rawView.truncated" class="detail-note">原始内容已在读取时截断，按原样显示，无法格式化为多行 JSON。</p>
            <p v-else-if="rawView.pretty" class="raw-hint">已将单行 JSON 格式化为多行。</p>
            <pre v-if="rawView.text" class="raw-pre">{{ rawView.text }}</pre>
            <p v-else class="detail-empty">该事件没有原始内容。</p>
          </div>
        </div>
      </template>
      <template v-if="detailOpen && tab === 'raw' && rawView.text" #footer>
        <span class="raw-status" role="status">{{ copyState }}</span>
        <BaButton size="sm" @click="copyRaw">复制原始内容</BaButton>
      </template>
    </BaDialog>
  </div>
</template>

<style scoped src="./conversation-trace.css"></style>
