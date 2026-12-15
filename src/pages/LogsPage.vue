<script lang="ts" setup>
/**
 * 日志页：看启动器自己的运行日志。
 *
 * 排障时最先要看的就是这里：启动参数、围栏可选项、dsh 的退出码、凭据合并结果
 * 都在日志里。默认只读文件尾部最近的 3000 行，避免日志涨大后把整份内容塞进界面。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import { errorMessage, logPath, openPath, readLog } from "../libs/ipc";

/** 只读取日志尾部最近这些行。 */
const LOG_LIMIT = 3000;
/** 判定「已在底部」的像素容差。 */
const BOTTOM_TOLERANCE = 24;

const content = ref("");
const path = ref("");
const loading = ref(false);
const error = ref<string | null>(null);
/** 自动刷新开关，默认开；排查历史问题时可以关掉。 */
const autoRefresh = ref(true);
/** 是否跟随底部：用户往上翻后暂停跟随，点「回到底部」后恢复。 */
const following = ref(true);

const panel = ref<HTMLElement | null>(null);

let timer: number | undefined;
let restoredTop: number | undefined;

/** 日志行，按行拆开便于着色。 */
const lines = computed(() => (content.value ? content.value.split("\n") : []));

/** 滚动窗口满了以后，找出旧尾部仍保留在新窗口开头的行数。 */
function overlap(before: string[], after: string[]): number {
  if (!after.length) return 0;
  const failure = new Uint32Array(after.length);
  for (let i = 1, j = 0; i < after.length; i++) {
    while (j && after[i] !== after[j]) j = failure[j - 1];
    if (after[i] === after[j]) j++;
    failure[i] = j;
  }
  let count = 0;
  for (const line of before) {
    while (count && (count === after.length || line !== after[count])) count = failure[count - 1];
    if (line === after[count]) count++;
  }
  return count;
}

/** 按级别给行着色。 */
function lineClass(line: string): string {
  if (line.includes("| ERROR |")) return "is-error";
  if (line.includes("| WARN  |") || line.includes("| WARN |")) return "is-warn";
  if (line.includes("| DEBUG |")) return "is-debug";
  if (line.includes("| TRACE |")) return "is-trace";
  return "is-info";
}

function isAtBottom(el: HTMLElement): boolean {
  return el.scrollHeight - el.scrollTop - el.clientHeight <= BOTTOM_TOLERANCE;
}

function handleScroll() {
  const el = panel.value;
  if (!el) return;
  if (el.scrollTop === restoredTop) return;
  restoredTop = undefined;
  following.value = isAtBottom(el);
}

function scrollToBottom() {
  const el = panel.value;
  if (!el) return;
  el.scrollTop = el.scrollHeight;
}

function jumpToBottom() {
  restoredTop = undefined;
  following.value = true;
  scrollToBottom();
}

async function refresh() {
  if (loading.value) return;
  loading.value = true;
  error.value = null;
  try {
    const [text, file] = await Promise.all([readLog(LOG_LIMIT), path.value || logPath()]);
    path.value = file;
    if (text === content.value) return;
    const el = panel.value;
    const keepFollowing = following.value;
    const before = lines.value;
    const count = !keepFollowing && el ? overlap(before, text ? text.split("\n") : []) : 0;
    const oldFirst = el?.children[0] as HTMLElement | undefined;
    const firstSurvivor = count ? el?.children[before.length - count] as HTMLElement | undefined : undefined;
    const removedHeight = firstSurvivor && oldFirst ? firstSurvivor.offsetTop - oldFirst.offsetTop : 0;
    const preservedTop = count ? Math.max(0, (el?.scrollTop ?? 0) - removedHeight) : 0;
    content.value = text;
    await nextTick();
    if (keepFollowing) {
      scrollToBottom();
    } else if (el && panel.value === el) {
      // 保留同一行；原位置已滑出 3000 行窗口时，停在最早可见的位置。
      el.scrollTop = preservedTop;
      restoredTop = el.scrollTop;
    }
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

function stopTimer() {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

function applyAutoRefresh(enabled: boolean) {
  autoRefresh.value = enabled;
  stopTimer();
  if (enabled) {
    timer = window.setInterval(() => {
      void refresh();
    }, 2000);
  }
}

async function openLogDir() {
  if (!path.value) return;
  // 打开日志所在目录，而不是文件本身：文件可能被外部编辑器锁住。
  const dir = path.value.replace(/[^/\\]+$/, "");
  try {
    await openPath(dir);
  } catch (cause) {
    error.value = errorMessage(cause);
  }
}

async function copyContent() {
  try {
    await navigator.clipboard.writeText(content.value);
  } catch (cause) {
    error.value = `复制失败：${errorMessage(cause)}`;
  }
}

onMounted(() => {
  void refresh();
  applyAutoRefresh(autoRefresh.value);
});
onBeforeUnmount(stopTimer);
</script>

<template>
  <div class="dshl-page">
    <header class="dshl-page-head">
      <div>
        <h2>日志</h2>
        <p class="dshl-page-desc">
          启动器自己的运行记录。启动参数、围栏选项、dsh 退出码与凭据合并结果都在这里。
        </p>
      </div>
      <div class="head-buttons">
        <BaButton
          variant="secondary"
          angle="0"
          size="sm"
          :icon="autoRefresh ? 'pause' : 'play'"
          :disabled="loading"
          @click="applyAutoRefresh(!autoRefresh)"
        >
          {{ autoRefresh ? "停止自动刷新" : "自动刷新" }}
        </BaButton>
        <BaButton
          variant="white"
          icon-only
          icon="refresh"
          aria-label="刷新"
          title="刷新"
          :disabled="loading"
          @click="refresh"
        />
        <BaButton
          variant="white"
          icon-only
          icon="folder"
          aria-label="打开日志目录"
          title="打开日志目录"
          :disabled="!path"
          @click="openLogDir"
        />
      </div>
    </header>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>

    <div class="log-toolbar">
      <span class="dshl-mono log-path" :title="path">{{ path || "（尚未确定日志路径）" }}</span>
      <span class="limit-field">最近 {{ LOG_LIMIT }} 行</span>
      <BaButton
        variant="ghost"
        angle="0"
        size="sm"
        icon="copy"
        :disabled="!content"
        @click="copyContent"
      >
        复制全部
      </BaButton>
    </div>

    <div class="log-panel-wrap">
      <div ref="panel" class="dshl-log-panel" @scroll="handleScroll">
        <p v-if="loading && !content" class="log-empty">正在读取…</p>
        <p v-else-if="!content" class="log-empty">日志还是空的。</p>
        <pre
          v-for="(line, index) in lines"
          :key="index"
          class="log-line"
          :class="lineClass(line)"
        >{{ line }}</pre>
      </div>
      <BaButton
        v-if="!following"
        class="log-jump"
        variant="primary"
        angle="0"
        size="sm"
        icon="chevron"
        @click="jumpToBottom"
      >
        回到底部
      </BaButton>
    </div>
  </div>
</template>

<style scoped>
.head-buttons {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.log-toolbar {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}

.log-path {
  flex: 1;
  min-width: 200px;
  font-size: 0.74rem;
  color: var(--dshl-text-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.limit-field {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 0.8rem;
  color: var(--dshl-text-muted);
}

.log-panel-wrap {
  position: relative;
}

.dshl-log-panel {
  height: calc(100vh - 280px);
  min-height: 320px;
  overflow-y: auto;
  overflow-anchor: none;
  padding: 12px 14px;
  border-radius: 9px;
  background: var(--dshl-surface-soft);
  border: 1px solid var(--dshl-line-soft);
  font-family: "JetBrains Mono", "Fira Code", ui-monospace, monospace;
  font-size: 0.76rem;
  line-height: 1.6;
}

.log-jump {
  position: absolute;
  right: 16px;
  bottom: 14px;
  box-shadow: 0 4px 12px rgba(0, 0, 0, 0.14);
}

.log-empty {
  margin: 0;
  color: var(--dshl-text-muted);
  font-family: inherit;
}

.log-line {
  margin: 0;
  min-height: 1.6em;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* 与终端日志的级别配色一致：ERROR 红、WARN 黄、DEBUG 灰、TRACE 更浅 */
.log-line.is-error {
  color: var(--dshl-danger);
}

.log-line.is-warn {
  color: var(--dshl-launch);
}

.log-line.is-debug {
  color: var(--dshl-text-muted);
}

.log-line.is-trace {
  color: var(--dshl-text-faint);
}

.log-line.is-info {
  color: var(--dshl-text);
}
</style>
