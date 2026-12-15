<script lang="ts" setup>
/**
 * 右侧灵动岛宿主。
 *
 * 布局思路完全照 TMML 的 IslandHost：**胶囊是 flex 列里的普通元素**，靠
 * `transition-group` 的 move 过渡自然让位；只有展开的面板做几何形变动画。
 * 不手算每个胶囊的坐标——那样没有过渡、切换时会跳。
 *
 * 与 TMML 的差别只有方向：它的 Dock 贴在视口底部横排，这里贴在视口右侧竖排。
 *
 * 状态机沿用 TMML 的关键约定：
 * - normal 正常可见 / hold 锁宽占位（被点的胶囊在形变期间隐形但保留布局）；
 * - 展开时面板从被点胶囊的矩形生长到终态；
 * - 收起时把该会话置顶，其余胶囊自然让位。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import IslandPanel from "./IslandPanel.vue";
import {
  EASE_EMPHASIZED,
  EASE_STANDARD,
  applyGeom,
  geomKeyframes,
  geomOfEl,
  layoutRectOf,
  panelGeomFor,
  prefersReducedMotion,
  waitFrames,
  type IslandGeom,
} from "../libs/island";
import {
  isTerminal,
  statusDotClass,
  statusText,
  useRunningStore,
  type RunningSession,
} from "../libs/running";
import { openUrl } from "../libs/ipc";

const {
  sessions,
  expandedId,
  logsBySid,
  collapseSession,
  destroySession,
  promoteSession,
} = useRunningStore();

const viewWidth = ref(window.innerWidth);
const viewHeight = ref(window.innerHeight);

function syncViewport() {
  viewWidth.value = window.innerWidth;
  viewHeight.value = window.innerHeight;
}

const panelRef = ref<HTMLElement | null>(null);
const pillRefs = ref<Record<number, HTMLElement | null>>({});
const morphing = ref(false);
/** 形变期间被点的胶囊隐形但要锁宽占位（TMML 的 hold 角色）。 */
const holdId = ref<number | null>(null);
/** 面板是否已经挂载（面板几何要等挂载后才有意义）。 */
const panelMounted = ref(false);

/** 按最近活跃排序，越靠上越新。 */
const ordered = computed(() =>
  [...sessions.value].sort((a, b) => b.lastActive - a.lastActive),
);

const expandedSession = computed(
  () => sessions.value.find((item) => item.id === expandedId.value) ?? null,
);

/** 面板终态几何：右侧一大块。 */
const panelGeom = computed<IslandGeom>(() =>
  panelGeomFor(viewWidth.value, viewHeight.value),
);

/** 点击胶囊：展开或收起。 */
async function onPillSelect(id: number) {
  if (morphing.value) return;
  if (expandedId.value === id) {
    await collapse();
    return;
  }
  await expand(id);
}

async function expand(id: number) {
  const session = sessions.value.find((item) => item.id === id);
  if (!session) return;

  morphing.value = true;
  promoteSession(id);
  holdId.value = id;
  expandedId.value = id;
  await nextTick();
  panelMounted.value = true;
  await nextTick();

  const panel = panelRef.value;
  const pill = pillRefs.value[id];
  const from = geomOfEl(pill, 28);
  const to = panelGeom.value;

  if (panel && from) {
    applyGeom(panel, to);
    if (!prefersReducedMotion()) {
      panel.animate(
        geomKeyframes(from, to, { from: { opacity: 0.5 }, to: { opacity: 1 } }),
        { duration: 320, easing: EASE_EMPHASIZED, fill: "none" },
      );
    }
  }
  // 形变结束：放开 hold，胶囊恢复正常显示（此刻它已在面板之下）
  await waitFrames(2);
  holdId.value = null;
  morphing.value = false;
}

async function collapse() {
  if (morphing.value) return;
  const current = expandedId.value;
  if (current === null) return;

  morphing.value = true;
  const panel = panelRef.value;
  const pill = pillRefs.value[current];
  const from = panel ? geomOfEl(panel, 24) : null;
  const to = pill ? layoutRectOf(pill) : null;

  if (panel && from && to && !prefersReducedMotion()) {
    await panel
      .animate(
        geomKeyframes(from, { ...to, radius: 28 }, { from: { opacity: 1 }, to: { opacity: 0 } }),
        { duration: 240, easing: EASE_STANDARD, fill: "none" },
      ).finished.catch(() => undefined);
  }

  collapseSession();
  panelMounted.value = false;
  promoteSession(current);
  morphing.value = false;
}

/** 打开实例的 Web 界面（用抓到带 token 的完整地址）。 */
async function openSession(session: RunningSession) {
  if (session.url) await openUrl(session.url);
}

/** 关闭会话记录：运行中的不能关。 */
async function closeSessionRecord(session: RunningSession) {
  if (!isTerminal(session.status)) return;
  destroySession(session.id);
}

onMounted(() => {
  syncViewport();
  window.addEventListener("resize", syncViewport);
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", syncViewport);
});

// 会话消失（被删除）时收起面板
watch(sessions, (list) => {
  if (expandedId.value !== null && !list.some((item) => item.id === expandedId.value)) {
    collapseSession();
    panelMounted.value = false;
  }
});

watch(expandedId, (id) => {
  if (id !== null && !panelMounted.value && !morphing.value) void expand(id);
});
</script>

<template>
  <div class="island-layer">
    <!-- 展开面板：只有它做几何形变 -->
    <div
      v-if="expandedSession && panelMounted"
      ref="panelRef"
      class="island-panel"
      :style="{
        left: `${panelGeom.left}px`,
        top: `${panelGeom.top}px`,
        width: `${panelGeom.width}px`,
        height: `${panelGeom.height}px`,
        borderRadius: `${panelGeom.radius}px`,
      }"
    >
      <IslandPanel
        :session="expandedSession"
        :logs="logsBySid[expandedSession.id] ?? []"
        @collapse="collapse"
        @destroy="closeSessionRecord(expandedSession)"
        @open="openSession(expandedSession)"
      />
    </div>

    <!-- 胶囊列：flex 竖排，靠 transition-group 自然让位 -->
    <div v-if="ordered.length" class="run-dock">
      <TransitionGroup name="dock" tag="div" class="run-dock-column">
        <button
          v-for="session in ordered"
          :key="session.id"
          :ref="(el) => { pillRefs[session.id] = el as HTMLElement | null }"
          type="button"
          class="island-pill"
          :class="{
            'is-expanded': expandedId === session.id,
            'is-hold': holdId === session.id,
          }"
          :title="`${session.instanceName} — ${statusText(session.status)}`"
          @click="onPillSelect(session.id)"
        >
          <span class="pill-dot" :class="statusDotClass(session.status)"></span>
          <span class="pill-label">{{ session.instanceName }}</span>
          <span class="pill-status">{{ statusText(session.status) }}</span>
        </button>
      </TransitionGroup>
    </div>
  </div>
</template>

<style scoped>
.island-layer {
  position: fixed;
  inset: 0;
  pointer-events: none;
  z-index: 2400;
}

/* Dock 贴右侧竖排；胶囊超出时纵向滚动 */
.run-dock {
  position: absolute;
  top: 50%;
  right: 14px;
  transform: translateY(-50%);
  max-height: calc(100vh - 220px);
  pointer-events: auto;
  display: flex;
}

.run-dock-column {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 6px;
  box-sizing: border-box;
  overflow-y: auto;
  overflow-x: hidden;
  /* 滚动条不占位，避免胶囊位置随内容跳动 */
  scrollbar-width: none;
}

.run-dock-column::-webkit-scrollbar {
  display: none;
}

/*
 * 胶囊：青蓝底 + 藏青字，白色描边与轻投影。
 * 文字与状态点保持正立，形状本身是圆角矩形而非纯圆。
 */
.island-pill {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 3px;
  width: 66px;
  height: 66px;
  padding: 6px 5px;
  border: 1px solid var(--dshl-pill-border);
  border-radius: 14px;
  cursor: pointer;
  flex: none;
  color: var(--dshl-pill-text);
  background: var(--dshl-pill-bg);
  box-shadow: 0 6px 16px var(--dshl-shadow-strong);
  transition:
    background-color 160ms ease,
    box-shadow 160ms ease,
    transform 160ms cubic-bezier(0.42, 0.34, 0.12, 1),
    opacity 200ms ease;
  overflow: hidden;
}

.island-pill:hover {
  box-shadow: 0 8px 20px var(--dshl-shadow-strong);
  transform: translateX(-2px);
}

.island-pill.is-expanded {
  background: var(--dshl-pill-active);
  color: var(--dshl-pill-active-text);
}

/*
 * hold：形变期间被点的胶囊隐形，但保留布局占位 —— TMML 的同一个约定。
 * 这样展开动画不会因为胶囊消失而让其余胶囊提前重排。
 */
.island-pill.is-hold {
  opacity: 0;
  pointer-events: none;
}

.pill-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
  background: currentColor;
  opacity: 0.85;
}

.pill-label {
  font-size: 0.66rem;
  font-weight: 800;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pill-status {
  font-size: 0.58rem;
  opacity: 0.82;
  white-space: nowrap;
}

/* 与 TMML 一致的入场 / 离场 / 让位过渡 */
.dock-enter-active,
.dock-leave-active,
.dock-move {
  transition: all 0.3s cubic-bezier(0.4, 0, 0.2, 1);
}

.dock-enter-from {
  opacity: 0;
  transform: scale(0.6) translateX(14px);
}

.dock-leave-to {
  opacity: 0;
  transform: scale(0.6);
}

.dock-leave-active {
  position: absolute;
}

/* 展开面板：白底卡片，上沿一条青色细线 */
.island-panel {
  position: absolute;
  pointer-events: auto;
  background: var(--dshl-surface);
  border: 1px solid var(--dshl-line);
  box-shadow: 0 16px 44px var(--dshl-shadow-strong);
  overflow: hidden;
  display: flex;
  flex-direction: column;
  will-change: left, top, width, height, border-radius;
}

@media (prefers-reduced-motion: reduce) {
  .island-pill,
  .dock-enter-active,
  .dock-leave-active,
  .dock-move {
    transition: none;
  }
}
</style>
