<script lang="ts" setup>
/**
 * 设置页：registry、Node 路径、默认开关与体检。
 */
import { onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import BaIcon from "../components/BaIcon.vue";
import { checkHealth, errorMessage, getSettings, logPath, openPath, setSettings } from "../libs/ipc";
import { setThemeMode, themeMode, type ThemeMode } from "../libs/theme";
import type { Health, Settings } from "../types";

const settings = ref<Settings | null>(null);
/** 日志文件路径，用于在设置页显示与打开目录。 */
const logFile = ref("");
const health = ref<Health | null>(null);
const loading = ref(true);
const saving = ref(false);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);

const presetRegistries = [
  { label: "npm 官方源", value: "https://registry.npmjs.org/" },
  { label: "淘宝镜像", value: "https://registry.npmmirror.com/" },
];

/** 外观三选一：跟随系统、浅色、深色。选择立即生效，不需要点保存。 */
const themeOptions: { value: ThemeMode; label: string; desc: string }[] = [
  { value: "auto", label: "跟随系统", desc: "随桌面深浅色自动切换" },
  { value: "light", label: "浅色", desc: "BA 日间配色" },
  { value: "dark", label: "深色", desc: "夜空蓝底，亮面按钮不变" },
];

function chooseTheme(mode: ThemeMode) {
  setThemeMode(mode);
}

async function refresh() {
  loading.value = true;
  error.value = null;
  try {
    const [current, report, file] = await Promise.all([
      getSettings(),
      checkHealth(),
      logPath().catch(() => ""),
    ]);
    settings.value = current;
    health.value = report;
    logFile.value = file;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

async function save() {
  if (!settings.value) return;
  saving.value = true;
  error.value = null;
  notice.value = null;
  try {
    await setSettings(settings.value);
    notice.value = "已保存。";
    health.value = await checkHealth();
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    saving.value = false;
  }
}

async function openLogDir() {
  if (!logFile.value) return;
  const dir = logFile.value.replace(/[^/\\]+$/, "");
  try {
    await openPath(dir);
  } catch (cause) {
    error.value = errorMessage(cause);
  }
}

function itemLabel(key: string): string {
  switch (key) {
    case "node":
      return "Node";
    case "npm":
      return "npm";
    case "bwrap":
      return "bubblewrap";
    case "datadir":
      return "数据目录";
    default:
      return key;
  }
}

onMounted(refresh);
</script>

<template>
  <div class="dshl-page">
    <header class="dshl-page-head">
      <div>
        <h2>设置</h2>
        <p class="dshl-page-desc">安装来源、运行时路径与默认开关。</p>
      </div>
      <BaButton
        variant="white"
        icon-only
        icon="refresh"
        aria-label="重新体检"
        title="重新体检"
        :disabled="loading"
        @click="refresh"
      />
    </header>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>
    <p v-if="notice" class="dshl-note">{{ notice }}</p>

    <!-- 外观 -->
    <section>
      <h3 class="dshl-section-title">外观</h3>
      <div class="dshl-panel appearance-panel">
        <div class="theme-choice" role="radiogroup" aria-label="外观模式">
          <label v-for="option in themeOptions" :key="option.value" class="theme-option">
            <input
              type="radio"
              name="dshl-theme"
              :value="option.value"
              :checked="themeMode === option.value"
              @change="chooseTheme(option.value)"
            />
            <span class="theme-option__label">{{ option.label }}</span>
            <span class="theme-option__desc">{{ option.desc }}</span>
          </label>
        </div>
        <p class="dshl-hint">
          深色模式沿用同一套 BA 视觉：只换承载面与文字层级，青蓝与黄色亮面按钮不变；
          跟随系统时会随桌面主题自动切换。选择立即生效并记住。
        </p>
      </div>
    </section>

    <!-- 体检 -->
    <section>
      <h3 class="dshl-section-title">环境体检</h3>
      <div class="dshl-panel">
        <p v-if="loading && !health" class="dshl-note">正在体检…</p>
        <ul v-else-if="health" class="health-list">
          <li v-for="item in health.items" :key="item.key" class="health-row">
            <!-- 状态用图标 + 文字：只靠颜色分不清好坏 -->
            <BaIcon
              :name="item.ok ? 'check' : 'warn'"
              :size="20"
              :class="item.ok ? 'icon-ok' : 'icon-warn'"
            />
            <div class="health-text">
              <span class="health-name">{{ itemLabel(item.key) }}</span>
              <span v-if="item.detail" class="health-detail dshl-mono">{{ item.detail }}</span>
              <span v-if="item.problem" class="health-problem">{{ item.problem }}</span>
            </div>
          </li>
        </ul>
        <p class="dshl-note">
          bubblewrap 缺失不影响安装与启动，只影响实例围栏开关。
        </p>
      </div>
    </section>

    <!-- 设置项 -->
    <section v-if="settings">
      <h3 class="dshl-section-title">安装与运行时</h3>
      <div class="dshl-panel form-panel">
        <div class="dshl-field">
          <label class="dshl-label" for="set-registry">npm registry</label>
          <input
            id="set-registry"
            v-model="settings.registry"
            type="text"
            class="dshl-input dshl-mono"
            :disabled="saving"
          />
          <span class="dshl-hint">
            国内网络慢的话可以换镜像：
            <button
              v-for="preset in presetRegistries"
              :key="preset.value"
              type="button"
              class="preset"
              @click="settings.registry = preset.value"
            >
              {{ preset.label }}
            </button>
          </span>
        </div>

        <div class="dshl-field">
          <label class="dshl-label" for="set-node">Node 路径（可选）</label>
          <input
            id="set-node"
            v-model="settings.nodePath"
            type="text"
            class="dshl-input dshl-mono"
            placeholder="留空则用 PATH 上的 node"
            :disabled="saving"
          />
          <span class="dshl-hint">
            dsh 要求 Node ^24.22.3 或 >=26.13.1；版本页会显示各版本自己的要求。
          </span>
        </div>
      </div>

      <h3 class="dshl-section-title section-gap">新建实例的默认值</h3>
      <div class="dshl-panel form-panel">
        <label class="dshl-switch">
          <input
            type="checkbox"
            role="switch"
            :checked="settings.defaultShareCredentials"
            :disabled="saving"
            @change="settings.defaultShareCredentials = ($event.target as HTMLInputElement).checked"
          />
          <span class="dshl-switch-text">默认共享账号登录态</span>
        </label>
        <label class="dshl-switch">
          <input
            type="checkbox"
            role="switch"
            :checked="settings.defaultSandbox"
            :disabled="saving"
            aria-describedby="default-sandbox-hint"
            @change="settings.defaultSandbox = ($event.target as HTMLInputElement).checked"
          />
          <span class="dshl-switch-text">默认启用 bwrap 围栏</span>
        </label>
        <span id="default-sandbox-hint" class="dshl-hint">
          仅影响跟随默认设置的新建实例，不会修改已有实例。
          开启：限制对宿主文件的写入，不限制读取或联网。
          关闭：实例可按当前系统用户的权限修改外部文件。
        </span>
      </div>

      <h3 class="dshl-section-title section-gap">日志</h3>
      <div class="dshl-panel form-panel">
        <p class="dshl-hint">
          启动器把启动参数、围栏选项、dsh 退出码与凭据合并结果都记在日志里。
          遇到问题先去日志页看最后几十行。
        </p>
        <p class="dshl-mono log-path">{{ logFile || "（尚未确定日志路径）" }}</p>
        <div class="log-actions">
          <BaButton variant="ghost" angle="0" size="sm" @click="$router.push('/logs')">
            查看日志
          </BaButton>
          <BaButton
            variant="ghost"
            angle="0"
            size="sm"
            :disabled="!logFile"
            @click="openLogDir"
          >
            打开日志目录
          </BaButton>
        </div>
      </div>

      <div class="block-actions">
        <BaButton icon="save" :loading="saving" :disabled="saving" @click="save">
          {{ saving ? "保存中…" : "保存设置" }}
        </BaButton>
      </div>
    </section>
  </div>
</template>

<style scoped>
.section-gap {
  margin-top: 20px;
}

.appearance-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* 三选一用卡片式单选：圆环 + 说明，选中只加青边和浅底 */
.theme-choice {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 10px;
}

.theme-option {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: start;
  gap: 4px 10px;
  padding: 12px 14px;
  border: 1px solid var(--dshl-line);
  border-radius: 8px;
  background: var(--dshl-surface-2);
  cursor: pointer;
}

.theme-option:hover {
  border-color: var(--dshl-line-hover);
}

.theme-option input {
  appearance: none;
  -webkit-appearance: none;
  width: 24px;
  height: 24px;
  margin: 0;
  border: 1px solid var(--dshl-line-strong);
  border-radius: 50%;
  background: var(--dshl-surface);
  box-shadow: inset 0 0 0 4px var(--dshl-surface-2);
  cursor: pointer;
}

.theme-option input:checked {
  border-color: #4cb9df;
  background: linear-gradient(130deg, #96efff, #35b8ee);
}

.theme-option:has(input:checked) {
  border-color: var(--dshl-cyan);
  background: var(--dshl-surface-3);
}

.theme-option:has(input:focus-visible) {
  outline: 3px solid var(--dshl-focus);
  outline-offset: 3px;
}

.theme-option__label {
  font-size: 0.9rem;
  font-weight: 800;
  color: var(--dshl-text);
  line-height: 1.5;
}

.theme-option__desc {
  grid-column: 2;
  font-size: 0.76rem;
  color: var(--dshl-text-muted);
  line-height: 1.5;
}

.form-panel {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.health-list {
  display: flex;
  flex-direction: column;
  gap: 11px;
  margin: 0 0 14px;
  padding: 0;
  list-style: none;
}

.health-row {
  display: flex;
  align-items: flex-start;
  gap: 11px;
}

.health-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.health-name {
  font-size: 0.9rem;
  font-weight: 700;
  color: var(--dshl-text);
}

.health-detail {
  font-size: 0.74rem;
  color: var(--dshl-text-muted);
}

.health-problem {
  font-size: 0.78rem;
  color: var(--dshl-danger);
  line-height: 1.5;
}

.icon-ok {
  color: var(--dshl-ok);
  margin-top: 2px;
}

.icon-warn {
  color: var(--dshl-danger);
  margin-top: 2px;
}

.preset {
  border: none;
  background: none;
  padding: 0 4px;
  color: var(--dshl-link);
  cursor: pointer;
  font-size: inherit;
  font-weight: 700;
  text-decoration: underline;
}

.block-actions {
  display: flex;
  justify-content: flex-end;
  margin-top: 14px;
}

.log-path {
  margin: 0;
  font-size: 0.74rem;
  color: var(--dshl-text-muted);
  overflow-wrap: anywhere;
}

.log-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
</style>
