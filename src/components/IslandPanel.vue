<script lang="ts" setup>
/**
 * 展开面板内容：实例状态、URL、实时日志、操作按钮。
 * 面板尺寸恒定（由宿主给定），这里只管内容与滚动。
 */
import { computed, nextTick, ref, watch } from "vue";
import BaButton from "./BaButton.vue";
import { errorMessage, stopInstance } from "../libs/ipc";
import {
  isTerminal,
  sessionElapsedMs,
  statusDotClass,
  statusText,
  type IslandLogLine,
  type RunningSession,
} from "../libs/running";

const props = defineProps<{
  session: RunningSession;
  logs: IslandLogLine[];
}>();

const emit = defineEmits<{
  (event: "collapse"): void;
  (event: "destroy"): void;
  (event: "open"): void;
}>();

const logArea = ref<HTMLElement | null>(null);
const busy = ref(false);
const feedback = ref<string | null>(null);

const terminal = computed(() => isTerminal(props.session.status));
const canStop = computed(() => !terminal.value);

/** 运行时长，仅活动中刷新。 */
const now = ref(Date.now());
let timer: number | undefined;

watch(
  () => props.session.status,
  () => {
    if (timer !== undefined) window.clearInterval(timer);
    now.value = Date.now();
    if (!terminal.value) {
      timer = window.setInterval(() => {
        now.value = Date.now();
      }, 1000);
    }
  },
  { immediate: true },
);

const elapsed = computed(() => formatElapsed(sessionElapsedMs(props.session, now.value)));

function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours > 0 ? `${hours} 时 ${pad(minutes)} 分` : `${pad(minutes)} 分 ${pad(seconds)} 秒`;
}

/** 状态提示语。 */
function statusHint(session: RunningSession): string {
  if (session.status === "launching") return "正在准备数据目录并拉起 dsh…";
  if (session.status === "running") {
    return session.url ? "已就绪，点右上角打开界面" : "正在等待 dsh 打印访问地址…";
  }
  if (session.status === "error") return session.message ?? "启动失败";
  return session.message ?? `已退出（代码 ${session.exitCode ?? "?"}）`;
}

/** 日志自动滚到底部。 */
function scrollToBottom() {
  const area = logArea.value;
  if (!area) return;
  area.scrollTop = area.scrollHeight;
}

watch(() => props.logs.length, async () => {
  await nextTick();
  scrollToBottom();
});

watch(() => props.session.status, async () => {
  await nextTick();
  scrollToBottom();
});

async function copyUrl() {
  if (!props.session.url) return;
  try {
    await navigator.clipboard.writeText(props.session.url);
    feedback.value = "已复制地址";
  } catch (error) {
    feedback.value = `复制失败：${errorMessage(error)}`;
  }
  window.setTimeout(() => (feedback.value = null), 2000);
}

async function handleStop() {
  busy.value = true;
  feedback.value = null;
  try {
    await stopInstance(props.session.instanceId);
    feedback.value = "已发送停止指令";
  } catch (error) {
    feedback.value = errorMessage(error);
  } finally {
    busy.value = false;
  }
}

async function handleOpen() {
  try {
    emit("open");
  } catch (error) {
    feedback.value = errorMessage(error);
  }
}

function handleDestroy() {
  emit("destroy");
  emit("collapse");
}

// 组件卸载时清掉计时器，避免泄漏
const stopTimer = () => {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
};
watch(() => props.session.id, stopTimer);
</script>

<template>
  <div class="panel">
    <!-- 头部 -->
    <header class="panel-head">
      <div class="head-main">
        <div class="head-text">
          <h3>{{ session.instanceName }}</h3>
          <p class="head-meta">
            dsh {{ session.version }}
            <template v-if="!terminal || session.status !== 'launching'"> · {{ elapsed }}</template>
          </p>
        </div>
        <span class="dshl-tag" :class="`is-${session.status}`">
          <span class="status-dot" :class="statusDotClass(session.status)"></span>
          {{ statusText(session.status) }}
        </span>
      </div>
      <div class="head-actions">
        <BaButton
          variant="secondary"
          angle="0"
          size="sm"
          icon-only
          icon="close"
          aria-label="收起"
          title="收起"
          @click="$emit('collapse')"
        />
      </div>
    </header>

    <!-- 状态与地址 -->
    <section class="panel-status">
      <p class="hint">{{ statusHint(session) }}</p>
      <div v-if="session.url" class="url-block">
        <div class="url-row">
          <span class="dshl-mono url-text" :title="session.url">{{ session.url }}</span>
          <BaButton
            variant="secondary"
            angle="0"
            size="sm"
            icon-only
            icon="copy"
            aria-label="复制地址"
            title="复制地址"
            @click="copyUrl"
          />
          <BaButton icon="open" @click="handleOpen">打开界面</BaButton>
        </div>
        <!-- 这条必须说清楚：地址里的 token 是首次访问的凭据，绕开它就会掉进配对页 -->
        <p class="url-hint">
          这个地址带本次会话的访问凭据。<strong>请用这里的按钮或这个地址打开</strong>，
          不要自己拼 <span class="dshl-mono">127.0.0.1:端口</span> 访问 —— 那样没有凭据，
          dsh 会让你输入带配对密钥的链接。
        </p>
      </div>
      <p v-else-if="!terminal" class="hint is-muted">
        dsh 启动后会打印带 token 的地址，启动器会自动抓取。
      </p>
      <p class="log-note">
        下面是 dsh 进程自己的终端输出。它是服务器，启动后只打印那一行地址，
        不再往这里写内容；对话与工具运行的记录在实例目录的
        <span class="dshl-mono">sessions/</span> 里，启动器的「日志」页则是启动器自己的运行记录。
      </p>
      <p v-if="feedback" class="feedback">{{ feedback }}</p>
    </section>

    <!-- 输出 -->
    <section ref="logArea" class="island-log">
      <p v-if="logs.length === 0" class="log-empty">还没有输出。</p>
      <pre v-for="(line, index) in logs" :key="index" class="log-line" :class="`is-${line.kind}`">{{ line.text }}</pre>
    </section>

    <!-- 底部操作 -->
    <footer class="panel-foot">
      <BaButton
        v-if="canStop"
        variant="secondary"
        :disabled="busy"
        icon="stop"
        @click="handleStop"
      >
        停止实例
      </BaButton>
      <BaButton
        v-else
        variant="ghost"
        angle="0"
        icon="delete"
        @click="handleDestroy"
      >
        关闭记录
      </BaButton>
      <span class="pid-info" v-if="session.pid">PID {{ session.pid }}</span>
    </footer>
  </div>
</template>

<style scoped>
.panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 14px 12px 10px 16px;
  border-bottom: 1px solid var(--dshl-line-soft);
  flex: none;
}

.head-main {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  flex: 1;
}

.head-text {
  min-width: 0;
  flex: 1;
}

.head-text h3 {
  margin: 0;
  font-size: 1.05rem;
  font-weight: 800;
  letter-spacing: -0.025em;
  color: var(--dshl-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.head-meta {
  margin: 2px 0 0;
  font-size: 0.76rem;
  color: var(--dshl-text-muted);
}

.status-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: currentColor;
  flex: none;
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex: none;
}

.panel-status {
  padding: 12px 16px;
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.hint {
  margin: 0;
  font-size: 0.86rem;
  line-height: 1.55;
  color: var(--dshl-text);
}

.hint.is-muted {
  color: var(--dshl-text-muted);
}

.url-block {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.url-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.log-note {
  margin: 0;
  font-size: 0.72rem;
  line-height: 1.55;
  color: var(--dshl-text-muted);
}

.url-hint {
  margin: 0;
  font-size: 0.72rem;
  line-height: 1.55;
  color: var(--dshl-text-muted);
}

.url-text {
  flex: 1;
  min-width: 0;
  padding: 7px 10px;
  border-radius: 7px;
  background: var(--dshl-surface-2);
  border: 1px solid var(--dshl-line-soft);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.feedback {
  margin: 0;
  font-size: 0.8rem;
  font-weight: 700;
  color: var(--dshl-link);
}

.island-log {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  margin: 0 16px;
  padding: 10px 12px;
  border-radius: 9px;
  background: var(--dshl-surface-soft);
  border: 1px solid var(--dshl-line-soft);
  font-family: "JetBrains Mono", "Fira Code", ui-monospace, monospace;
  font-size: 0.76rem;
  line-height: 1.55;
}

.log-empty {
  margin: 0;
  color: var(--dshl-text-muted);
  font-family: inherit;
}

.log-line {
  margin: 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.log-line.is-system {
  color: var(--dshl-link);
}

.log-line.is-app {
  color: var(--dshl-text);
}

.panel-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 16px 14px;
  flex: none;
}

.pid-info {
  font-size: 0.74rem;
  color: var(--dshl-text-muted);
  font-family: "JetBrains Mono", ui-monospace, monospace;
}
</style>
