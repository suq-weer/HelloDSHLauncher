<script lang="ts" setup>
/**
 * 版本页：列出可用版本与已安装版本，安装与删除。
 *
 * 安装脚本默认不放行：实测在 Linux x64 上拦下这些脚本不影响 dsh 运行
 *（node-pty 用自带 pty.node，koffi 自带预编译产物），不放行反而更安全。
 * 开关仍保留，供需要本地编译的平台/版本使用。
 */
import { computed, onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import { errorMessage, getVersionsView, installVersion, listAvailableVersions, removeVersion } from "../libs/ipc";
import type { AvailableVersion, InstalledVersion } from "../types";

const installed = ref<InstalledVersion[]>([]);
const available = ref<AvailableVersion[]>([]);
const dataRoot = ref("");
const registryUrl = ref("");

const loadingInstalled = ref(true);
const loadingAvailable = ref(false);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);

/** 是否显示预发布版。 */
const showPrerelease = ref(false);
/** 是否放行安装脚本。默认不放行：实测拦下不影响运行。 */
const allowScripts = ref(false);
/** 正在安装的版本号。 */
const installing = ref<string | null>(null);
const confirmAllowScripts = ref(false);

const filtered = computed(() =>
  available.value.filter((item) => showPrerelease.value || !item.prerelease),
);

const installedSet = computed(() => new Set(installed.value.map((item) => item.version)));

async function refreshInstalled() {
  loadingInstalled.value = true;
  error.value = null;
  try {
    const view = await getVersionsView();
    installed.value = view.installed;
    dataRoot.value = view.dataRoot;
    registryUrl.value = view.registry;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loadingInstalled.value = false;
  }
}

async function refreshAvailable() {
  loadingAvailable.value = true;
  error.value = null;
  try {
    available.value = await listAvailableVersions();
  } catch (cause) {
    error.value = `读取可用版本失败：${errorMessage(cause)}`;
  } finally {
    loadingAvailable.value = false;
  }
}

async function handleInstall(version: string) {
  // 放行安装脚本意味着会在本机跑依赖包的构建脚本，第一次要明确确认。
  if (allowScripts.value && !confirmAllowScripts.value) {
    const confirmed = window.confirm(
      "放行安装脚本意味着会在本机执行 dsh 依赖包的安装脚本（node-pty / koffi 等原生模块会尝试本地编译）。\n\n" +
        "绝大多数情况下没必要：这些包自带预编译产物，不放行也能正常运行。\n\n确定放行吗？",
    );
    if (!confirmed) return;
    confirmAllowScripts.value = true;
  }

  installing.value = version;
  notice.value = null;
  try {
    const result = await installVersion(version, allowScripts.value);
    notice.value = `已安装 ${result.version}（安装脚本${result.scriptsAllowed ? "已放行" : "未放行"}）`;
    await refreshInstalled();
    await refreshAvailable();
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    installing.value = null;
  }
}

async function handleRemove(version: string) {
  const confirmed = window.confirm(`确定删除版本 ${version} 吗？安装目录会被移除。`);
  if (!confirmed) return;
  try {
    await removeVersion(version);
    await refreshInstalled();
    await refreshAvailable();
  } catch (cause) {
    error.value = errorMessage(cause);
  }
}

onMounted(async () => {
  await refreshInstalled();
  await refreshAvailable();
});
</script>

<template>
  <div class="dshl-page">
    <header class="dshl-page-head">
      <div>
        <h2>版本</h2>
        <p class="dshl-page-desc">
          每个版本装在自己的目录里，互不影响。数据根：<span class="dshl-mono">{{ dataRoot }}</span>
        </p>
      </div>
      <div class="head-buttons">
        <BaButton
          variant="white"
          icon-only
          icon="refresh"
          aria-label="刷新"
          title="刷新"
          :disabled="loadingAvailable"
          @click="refreshAvailable"
        />
      </div>
    </header>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>
    <p v-if="notice" class="dshl-note">{{ notice }}</p>

    <!-- 已安装 -->
    <section>
      <h3 class="dshl-section-title">已安装</h3>
      <p v-if="loadingInstalled" class="dshl-note">正在读取…</p>
      <div v-else-if="installed.length === 0" class="dshl-empty">
        还没有安装任何版本。下面从可用版本里挑一个装。
      </div>
      <div v-else class="dshl-grid">
        <article v-for="item in installed" :key="item.version" class="version-card">
          <div class="version-head">
            <strong class="dshl-mono version-name">{{ item.version }}</strong>
            <span v-if="item.scriptsAllowed" class="dshl-tag">脚本已放行</span>
          </div>
          <dl class="version-meta">
            <div>
              <dt>Node 要求</dt>
              <dd class="dshl-mono">{{ item.nodeRequirement ?? "未声明" }}</dd>
            </div>
            <div>
              <dt>安装时间</dt>
              <dd>{{ new Date(item.installedAt).toLocaleString() }}</dd>
            </div>
          </dl>
          <div class="version-actions">
            <BaButton
              variant="ghost"
              angle="0"
              size="sm"
              icon="delete"
              @click="handleRemove(item.version)"
            >
              删除
            </BaButton>
          </div>
        </article>
      </div>
    </section>

    <!-- 可用版本 -->
    <section>
      <div class="section-head">
        <h3 class="dshl-section-title">可安装</h3>
        <div class="section-controls">
          <label class="dshl-switch">
            <input
              type="checkbox"
              role="switch"
              :checked="showPrerelease"
              @change="showPrerelease = ($event.target as HTMLInputElement).checked"
            />
            <span class="dshl-switch-text">显示预发布版</span>
          </label>
          <label class="dshl-switch">
            <input
              type="checkbox"
              role="switch"
              :checked="allowScripts"
              @change="allowScripts = ($event.target as HTMLInputElement).checked"
            />
            <span class="dshl-switch-text">放行安装脚本</span>
          </label>
        </div>
      </div>

      <p class="dshl-note">
        安装脚本指 dsh 依赖里的原生模块构建（node-pty、koffi 等）。实测这些包自带预编译产物，
        <strong>不放行也能正常运行</strong>，所以默认关闭；只有需要本地编译的平台或版本才要打开。
        来源：<span class="dshl-mono">{{ registryUrl }}</span>
      </p>

      <p v-if="loadingAvailable" class="dshl-note">正在从 registry 读取版本列表…</p>
      <div v-else class="version-list">
        <div
          v-for="item in filtered"
          :key="item.version"
          class="version-row"
          :class="{ 'is-installed': installedSet.has(item.version) }"
        >
          <div class="row-main">
            <span class="dshl-mono row-version">{{ item.version }}</span>
            <span v-if="item.prerelease" class="dshl-tag chip-pre">预发布</span>
            <span v-if="item.nodeRequirement" class="row-node dshl-mono">
              Node {{ item.nodeRequirement }}
            </span>
          </div>
          <span v-if="installedSet.has(item.version)" class="row-tag">已安装</span>
          <BaButton
            v-else
            :loading="installing === item.version"
            :disabled="installing !== null"
            icon="download"
            @click="handleInstall(item.version)"
          >
            {{ installing === item.version ? "安装中…" : "安装" }}
          </BaButton>
        </div>
        <p v-if="filtered.length === 0" class="dshl-note">没有匹配的版本。</p>
      </div>
    </section>
  </div>
</template>

<style scoped>
.head-buttons {
  display: flex;
  align-items: center;
  gap: 8px;
}

.section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
}

.section-controls {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

/* 已安装版本：白色内容卡 + 左侧细青边 */
.version-card {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px 12px 20px;
  border-radius: 9px;
  background: var(--dshl-surface);
  border-left: 4px solid var(--dshl-cyan);
  box-shadow: 0 2px 6px var(--dshl-shadow-soft);
}

.version-head {
  display: flex;
  align-items: center;
  gap: 9px;
  flex-wrap: wrap;
}

.version-name {
  font-size: 0.98rem;
  font-weight: 700;
  color: var(--dshl-text);
}

.version-meta {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 7px 12px;
  margin: 0;
}

.version-meta dt {
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
}

.version-meta dd {
  margin: 0;
  font-size: 0.82rem;
  color: var(--dshl-text);
}

.version-actions {
  display: flex;
  justify-content: flex-end;
}

/* 可安装列表：平直圆角内容条，重复记录用这个而不是斜卡 */
.version-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.version-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 9px 14px;
  border-radius: 9px;
  background: var(--dshl-surface);
  box-shadow: 0 2px 5px var(--dshl-shadow-weak);
  transition: background-color 140ms ease;
}

.version-row:hover {
  background: var(--dshl-surface-soft);
}

.version-row.is-installed {
  opacity: 0.7;
}

.row-main {
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
  flex-wrap: wrap;
}

.row-version {
  font-size: 0.88rem;
  font-weight: 700;
  color: var(--dshl-text);
}

.row-node {
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
}

.row-tag {
  font-size: 0.76rem;
  font-weight: 700;
  color: var(--dshl-text-muted);
  white-space: nowrap;
}

.chip-pre {
  font-size: 0.7rem;
}
</style>
