<script lang="ts" setup>
/**
 * 实例页：Minecraft 式实例管理的对应物。
 * 每张卡片是一个独立 DSH_HOME 的实例，能启动、停止、打开界面、编辑、删除。
 */
import { computed, onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import BaIcon from "../components/BaIcon.vue";
import InstanceEditor from "../components/InstanceEditor.vue";
import {
  checkSandbox,
  deleteInstance,
  errorMessage,
  getVersionsView,
  launchInstance,
  listInstances,
  openPath,
  openUrl,
  refreshSharedLogin,
  stopInstance,
} from "../libs/ipc";
import { useRunningStore, type RunningSession } from "../libs/running";
import type { InstanceView, InstalledVersion } from "../types";

const instances = ref<InstanceView[]>([]);
const versions = ref<InstalledVersion[]>([]);
const loading = ref(true);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);
const sandboxAvailable = ref(false);

/** 每张卡片的忙碌状态，按实例 id。 */
const busy = ref<Record<string, boolean>>({});

const editorOpen = ref(false);
const editing = ref<InstanceView | null>(null);

const { sessions, expandSession } = useRunningStore();

const empty = computed(() => !loading.value && instances.value.length === 0);

async function refresh() {
  loading.value = true;
  error.value = null;
  try {
    const [list, view, sandbox] = await Promise.all([
      listInstances(),
      getVersionsView(),
      checkSandbox().catch(() => false),
    ]);
    instances.value = list;
    versions.value = view.installed;
    sandboxAvailable.value = sandbox;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

/** 该实例的运行中会话。 */
function sessionOf(id: string): RunningSession | undefined {
  return sessions.value.find((item) => item.instanceId === id);
}

function instanceState(item: InstanceView): "running" | "launching" | "idle" | "error" {
  const session = sessionOf(item.id);
  if (!session) return "idle";
  if (session.status === "error") return "error";
  if (session.status === "launching" || session.status === "running") return "running";
  return "idle";
}

/** 状态标签的文字。 */
function stateLabel(item: InstanceView): string {
  const session = sessionOf(item.id);
  if (!session) return "未启动";
  switch (session.status) {
    case "launching":
      return "启动中";
    case "running":
      return session.url ? "运行中" : "等待地址";
    case "error":
      return "启动失败";
    default:
      return "已停止";
  }
}

async function handleLaunch(item: InstanceView) {
  busy.value = { ...busy.value, [item.id]: true };
  notice.value = null;
  try {
    await useRunningStore().initSessionEvents();
    const reply = await launchInstance(item.id);
    // 先登记再展开，保证面板一打开就有内容。
    const { registerSession } = useRunningStore();
    registerSession({
      sessionId: reply.sessionId,
      instanceId: item.id,
      instanceName: item.name,
      version: item.config.version,
    });
    expandSession(reply.sessionId);
    await refresh();
  } catch (cause) {
    notice.value = errorMessage(cause);
  } finally {
    busy.value = { ...busy.value, [item.id]: false };
  }
}

async function handleStop(item: InstanceView) {
  busy.value = { ...busy.value, [item.id]: true };
  try {
    await stopInstance(item.id);
    // 停止后回写共享登录态
    await refreshSharedLogin().catch(() => undefined);
    await refresh();
  } catch (cause) {
    notice.value = errorMessage(cause);
  } finally {
    busy.value = { ...busy.value, [item.id]: false };
  }
}

async function handleOpen(item: InstanceView) {
  const session = sessionOf(item.id);
  if (!session?.url) {
    notice.value = "该实例还没打印出访问地址，稍等片刻再试";
    return;
  }
  try {
    await openUrl(session.url);
  } catch (cause) {
    notice.value = errorMessage(cause);
  }
}

async function handleDelete(item: InstanceView) {
  const running = instanceState(item) === "running";
  if (running) {
    notice.value = "实例正在运行，请先停止再删除";
    return;
  }
  const confirmed = window.confirm(
    `确定删除实例「${item.name}」吗？\n\n它的会话、插件与配置都在 ${item.home}，\n删除后目录会被移到回收站（trash），不会立即物理删除。`,
  );
  if (!confirmed) return;
  busy.value = { ...busy.value, [item.id]: true };
  try {
    await deleteInstance(item.id);
    await refresh();
  } catch (cause) {
    notice.value = errorMessage(cause);
  } finally {
    busy.value = { ...busy.value, [item.id]: false };
  }
}

function openEditor(item: InstanceView | null) {
  editing.value = item;
  editorOpen.value = true;
}

async function onEditorSaved() {
  editorOpen.value = false;
  await refresh();
}

async function handleOpenHome(item: InstanceView) {
  try {
    await openPath(item.home);
  } catch (cause) {
    notice.value = errorMessage(cause);
  }
}

onMounted(refresh);
</script>

<template>
  <div class="dshl-page">
    <header class="dshl-page-head">
      <div>
        <h2>实例</h2>
        <p class="dshl-page-desc">
          点击卡片可管理该实例的 DSH 插件、配置、对话记录和工作区。
        </p>
      </div>
      <div class="head-buttons">
        <BaButton
          variant="white"
          icon-only
          icon="refresh"
          aria-label="刷新"
          title="刷新"
          :disabled="loading"
          @click="refresh"
        />
        <BaButton icon="plus" @click="openEditor(null)">新建实例</BaButton>
      </div>
    </header>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>
    <p v-if="notice" class="dshl-note is-warn">{{ notice }}</p>

    <p v-if="loading && instances.length === 0" class="dshl-note">正在读取实例…</p>

    <div v-if="empty" class="dshl-empty">
      <p>还没有实例。</p>
      <p class="dshl-page-desc">
        先去
        <RouterLink to="/versions">版本页</RouterLink>
        装一个 dsh 版本，再回来新建实例。
      </p>
    </div>

    <div v-else class="dshl-grid">
      <article
        v-for="item in instances"
        :key="item.id"
        class="instance-card"
        :class="{ 'is-running': instanceState(item) === 'running' }"
      >
        <div class="card-body">
          <div class="card-head">
            <h3 class="card-title" :title="item.name">
              <RouterLink class="card-link" :to="{ name: 'instance-manage', params: { id: item.id } }">
                {{ item.name }}<span class="sr-only">：管理实例</span>
              </RouterLink>
            </h3>
            <!-- 状态用文字标签而不是裸圆点：圆点要靠颜色猜，标签一眼可读 -->
            <span class="dshl-tag" :class="`is-${instanceState(item)}`">
              <span class="status-dot" :class="`dot-${instanceState(item)}`"></span>
              {{ stateLabel(item) }}
            </span>
          </div>

          <dl class="card-meta">
            <div>
              <dt>版本</dt>
              <dd class="dshl-mono">
                {{ item.config.version }}
                <span v-if="!item.versionReady" class="warn-inline">未安装</span>
              </dd>
            </div>
            <div>
              <dt>profile</dt>
              <dd class="dshl-mono">{{ item.config.profile }}</dd>
            </div>
            <div>
              <dt>围栏</dt>
              <dd>{{ item.config.sandbox ? "已开启" : "关闭" }}</dd>
            </div>
            <div>
              <dt>登录态</dt>
              <dd>{{ item.config.shareCredentials ? "共享" : "独立" }}</dd>
            </div>
          </dl>

          <p class="card-path dshl-mono" :title="item.home">
            <BaIcon name="folder" :size="15" />
            {{ item.home }}
          </p>

          <button
            v-if="sessionOf(item.id)?.url"
            type="button"
            class="card-url dshl-mono"
            :title="sessionOf(item.id)!.url!"
            @click="handleOpen(item)"
          >
            <BaIcon name="open" :size="14" />
            {{ sessionOf(item.id)!.url }}
          </button>
        </div>

        <div class="card-actions">
          <div class="action-primary">
            <span class="card-manage" aria-hidden="true">管理实例 <span>›</span></span>
            <BaButton
              v-if="instanceState(item) === 'idle'"
              :loading="busy[item.id]"
              :disabled="!item.versionReady || busy[item.id]"
              icon="play"
              @click="handleLaunch(item)"
            >
              {{ busy[item.id] ? "启动中…" : "启动" }}
            </BaButton>
            <BaButton
              v-else
              variant="secondary"
              :disabled="busy[item.id]"
              icon="stop"
              @click="handleStop(item)"
            >
              停止
            </BaButton>

            <BaButton
              variant="ghost"
              angle="0"
              size="sm"
              :disabled="!sessionOf(item.id)?.url"
              icon="open"
              @click="handleOpen(item)"
            >
              打开
            </BaButton>
          </div>

          <div class="action-icons">
          <BaButton
            variant="secondary"
            angle="0"
            size="sm"
            icon-only
            icon="folder"
            aria-label="打开实例目录"
            title="打开实例目录（DSH_HOME）"
            @click="handleOpenHome(item)"
          />
          <BaButton
            variant="secondary"
            angle="0"
            size="sm"
            icon-only
            icon="edit"
            aria-label="编辑"
            title="编辑实例"
            @click="openEditor(item)"
          />
          <BaButton
            variant="secondary"
            angle="0"
            size="sm"
            icon-only
            icon="delete"
            aria-label="删除"
            title="删除实例"
            @click="handleDelete(item)"
          />
          </div>
        </div>
      </article>
    </div>

    <InstanceEditor
      v-if="editorOpen"
      :open="editorOpen"
      :instance="editing"
      :versions="versions"
      :sandbox-available="sandboxAvailable"
      @close="editorOpen = false"
      @saved="onEditorSaved"
    />
  </div>
</template>

<style scoped>
.head-buttons {
  display: flex;
  align-items: center;
  gap: 10px;
}

/*
 * 实例卡：白色底 + 左侧连续青边 + 左下浅蓝三角，是 BA 列表卡的形状。
 * 文字与图标保持正立，斜面只在装饰层。
 */
.instance-card {
  position: relative;
  isolation: isolate;
  /* 装饰层不许溢出卡片边界 */
  overflow: hidden;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px 18px 12px 26px;
  border-radius: 8px;
  background: var(--dshl-surface);
  box-shadow: 0 3px 8px var(--dshl-shadow-soft);
  transition:
    transform 160ms cubic-bezier(0.42, 0.34, 0.12, 1),
    box-shadow 160ms ease;
}

/* 连续青色斜边：窄条 + 下端斜切收口，不把整张卡拉歪 */
.instance-card::before {
  content: "";
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  z-index: 0;
  width: 13px;
  background: var(--dshl-cyan);
  /* 下端斜切，形成 BA 列表卡的斜边收口 */
  clip-path: polygon(0 0, 100% 0, 100% calc(100% - 30px), 0 100%);
  pointer-events: none;
}

/* 左下浅蓝三角足部：贴在斜边收口下方 */
.instance-card::after {
  content: "";
  position: absolute;
  left: 13px;
  bottom: 0;
  z-index: 0;
  width: 40px;
  height: 26px;
  background: var(--dshl-card-foot);
  clip-path: polygon(0 100%, 0 0, 100% 100%);
  pointer-events: none;
}

/* 实例链接覆盖卡片，独立操作仍保有自己的点击区域。 */
.card-link {
  color: inherit;
  text-decoration: none;
}

.card-link::after {
  content: "";
  position: absolute;
  inset: 0;
  z-index: 1;
  cursor: pointer;
}

.card-link:focus-visible::after {
  outline: 2px solid var(--dshl-link);
  outline-offset: -3px;
  border-radius: 8px;
}

.card-url,
.card-actions {
  position: relative;
  z-index: 2;
}
.card-actions { pointer-events: none; }
.card-actions button { pointer-events: auto; }

/* 悬停轻微上浮：可点击的卡片要有响应 */
.instance-card:hover {
  transform: translateY(-2px);
  box-shadow: 0 6px 14px var(--dshl-shadow-strong);
}

/* 运行中的实例左缘加一条深蓝强调，扫一眼就能分出哪些在跑 */
.instance-card.is-running {
  box-shadow:
    inset 3px 0 0 var(--dshl-card-running),
    0 3px 8px var(--dshl-shadow-soft);
}

.card-body {
  display: flex;
  flex-direction: column;
  gap: 11px;
  flex: 1;
}

.card-head {
  display: flex;
  align-items: center;
  gap: 10px;
}

.card-title {
  margin: 0;
  font-size: 1.12rem;
  font-weight: 800;
  letter-spacing: -0.025em;
  color: var(--dshl-text);
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.status-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: currentColor;
  flex: none;
}

.card-meta {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 12px;
  margin: 0;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--dshl-surface-2);
  border: 1px solid var(--dshl-line-soft);
}

.card-meta dt {
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
  margin-bottom: 2px;
}

.card-meta dd {
  margin: 0;
  font-size: 0.84rem;
  color: var(--dshl-text);
}

.warn-inline {
  display: inline-block;
  margin-left: 6px;
  padding: 1px 6px;
  border-radius: 3px;
  background: var(--dshl-danger-bg);
  color: var(--dshl-danger-text);
  font-size: 0.68rem;
}

.card-path {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
  overflow: hidden;
}

/* 地址可点：点它等价于「打开」，省掉一次移动鼠标 */
.card-url {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 7px 11px;
  border: 0;
  border-radius: 7px;
  background: var(--dshl-note-bg);
  border-left: 4px solid var(--dshl-cyan);
  color: var(--dshl-note-text);
  font-size: 0.72rem;
  text-align: left;
  overflow: hidden;
  cursor: pointer;
  text-decoration: none;
  transition: background-color 140ms ease;
}

.card-url:hover {
  background: var(--dshl-note-bg-hover);
}

/* 操作区分两组：主操作一行，图标操作一行右对齐，不互相挤窄 */
.card-actions {
  pointer-events: none;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 11px;
  margin-top: 2px;
  border-top: 1px solid var(--dshl-line-soft);
}

.card-actions :deep(button) {
  pointer-events: auto;
}

.card-manage {
  margin-right: auto;
  color: var(--dshl-link);
  font-size: 0.85rem;
  font-weight: 800;
}

.card-manage span { margin-left: 3px; }

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  clip-path: inset(50%);
  overflow: hidden;
}

.action-primary {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.action-icons {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 6px;
  flex-wrap: wrap;
}

@media (prefers-reduced-motion: reduce) {
  .instance-card,
  .card-url {
    transition: none;
  }

  .instance-card:hover {
    transform: none;
  }
}
</style>
