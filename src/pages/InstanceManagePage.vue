<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, ref } from "vue";
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute } from "vue-router";
import BaButton from "../components/BaButton.vue";
import BaDialog from "../components/BaDialog.vue";
import InstanceConfigs from "../components/InstanceConfigs.vue";
import InstanceConversations from "../components/InstanceConversations.vue";
import { errorMessage, getInstance, listInstancePlugins, listInstanceWorkspaces, openUrl, readInstancePlugin, setInstancePluginEnabled } from "../libs/ipc";
import type { InstalledPlugin, InstanceView, InstanceWorkspace, PluginDetail } from "../types";

const MarkdownPreview = defineAsyncComponent(() => import("../components/MarkdownPreview.vue"));

type Section = "plugins" | "config" | "sessions" | "workspaces";
const sections: { id: Section; label: string; description: string }[] = [
  { id: "plugins", label: "插件", description: "该实例 profile 中安装的 DSH 插件及其启用状态。" },
  { id: "config", label: "配置文件", description: "查看配置层，或编辑并保存实例的 YAML 配置。" },
  { id: "sessions", label: "对话记录", description: "搜索和阅读该实例保存的会话，不修改会话文件。" },
  { id: "workspaces", label: "工作区", description: "查看 DSH 注册的工作区，不扫描目录内容。" },
];
const id = String(useRoute().params.id);
const section = ref<Section>("plugins");
const instance = ref<InstanceView>();
const plugins = ref<InstalledPlugin[]>();
const workspaces = ref<InstanceWorkspace[]>();
const config = ref<InstanceType<typeof InstanceConfigs>>();
const heading = ref<HTMLElement>();
const loadingInstance = ref(true);
const instanceError = ref("");
const loadingSection = ref(false);
const sectionError = ref("");
const savingPlugin = ref<string>();
const pluginFeedback = ref<{ text: string; error?: boolean }>();
const detailName = ref<string>();
const selectedPlugin = computed(() => plugins.value?.find((plugin) => plugin.name === detailName.value));
const detail = ref<PluginDetail>();
const detailLoading = ref(false);
const detailError = ref("");
let request = 0;
let detailRequest = 0;

async function togglePlugin(plugin: InstalledPlugin) {
  if (savingPlugin.value || loadingSection.value) return;
  const enabled = !plugin.enabled;
  savingPlugin.value = plugin.name;
  pluginFeedback.value = undefined;
  try {
    await setInstancePluginEnabled(id, plugin.name, enabled);
    plugins.value = plugins.value?.map((item) => item.name === plugin.name ? { ...item, enabled } : item);
    pluginFeedback.value = { text: `已保存「${plugin.title ?? plugin.name}」的设置，下次启动该实例时生效。` };
  } catch (cause) {
    pluginFeedback.value = { text: errorMessage(cause), error: true };
  } finally {
    savingPlugin.value = undefined;
  }
}

async function showDetail(name: string) {
  const token = ++detailRequest;
  detailName.value = name;
  detail.value = undefined;
  detailError.value = "";
  detailLoading.value = true;
  try {
    const value = await readInstancePlugin(id, name);
    if (token === detailRequest) detail.value = value;
  } catch (cause) {
    if (token === detailRequest) detailError.value = errorMessage(cause);
  } finally {
    if (token === detailRequest) detailLoading.value = false;
  }
}

function closeDetail() {
  ++detailRequest;
  detailName.value = undefined;
}

function webUrl(raw: string) {
  const value = raw.replace(/^git\+/, "").replace(/^github:(?=[\w.-]+\/[\w.-]+$)/, "https://github.com/");
  try {
    const url = new URL(value);
    if (["http:", "https:"].includes(url.protocol) && !url.username && !url.password) return url.href;
  } catch { /* 非网页地址仍可作为文本查看 */ }
}

async function openPluginLink(raw: string) {
  const url = webUrl(raw);
  if (!url) return;
  const token = detailRequest;
  try {
    await openUrl(url);
  } catch (cause) {
    if (token === detailRequest) detailError.value = errorMessage(cause);
  }
}

async function loadSection() {
  const target = section.value;
  if (target !== "plugins" && target !== "workspaces") return;
  if (target === "plugins" && savingPlugin.value) return;
  const token = ++request;
  loadingSection.value = true;
  sectionError.value = "";
  try {
    if (target === "plugins") {
      const data = await listInstancePlugins(id);
      if (request === token) plugins.value = data;
    } else {
      const data = await listInstanceWorkspaces(id);
      if (request === token) workspaces.value = data;
    }
  } catch (cause) {
    if (request === token) sectionError.value = errorMessage(cause);
  } finally {
    if (request === token) loadingSection.value = false;
  }
}

function change(next: Section) {
  if (next === section.value || config.value?.mayDiscard() === false) return;
  ++request;
  loadingSection.value = false;
  sectionError.value = "";
  section.value = next;
  if ((next === "plugins" && !plugins.value) || (next === "workspaces" && !workspaces.value)) void loadSection();
}

async function init() {
  loadingInstance.value = true;
  instanceError.value = "";
  try {
    instance.value = await getInstance(id);
    void loadSection();
  } catch (cause) {
    instanceError.value = errorMessage(cause);
  } finally {
    loadingInstance.value = false;
  }
}
const mayLeave = () => config.value?.mayDiscard() !== false;
onBeforeRouteLeave(mayLeave);
onBeforeRouteUpdate(mayLeave);
onMounted(() => {
  void init();
  void nextTick(() => {
    heading.value?.closest(".dshl-main")?.scrollTo(0, 0);
    heading.value?.focus({ preventScroll: true });
  });
});
</script>

<template>
  <div class="dshl-page manage">
    <RouterLink :to="{ name: 'instances' }" class="return">‹ 返回实例列表</RouterLink>
    <header class="dshl-page-head manage-head">
      <div>
        <p class="eyebrow">DSH 实例管理</p>
        <h2 ref="heading" tabindex="-1">{{ instance?.name ?? '实例管理' }}</h2>
        <p v-if="instance" class="dshl-page-desc info"><code>{{ instance.config.profile }}</code><span>DSH {{ instance.config.version }}</span><span>{{ instance.running ? '运行中' : '未运行' }}</span></p>
      </div>
    </header>
    <p v-if="loadingInstance" class="dshl-note" role="status">正在读取实例…</p>
    <div v-else-if="instanceError" class="failure">
      <p class="dshl-note is-warn" role="alert">{{ instanceError }}</p>
      <BaButton variant="white" size="sm" @click="init">重试</BaButton>
    </div>
    <template v-else-if="instance">
      <nav aria-label="实例管理栏目" class="sections">
        <button v-for="item in sections" :key="item.id" type="button" :aria-current="section === item.id ? 'true' : undefined" @click="change(item.id)">{{ item.label }}</button>
      </nav>
      <section class="panel" aria-labelledby="section-title">
        <header class="section-head">
          <div>
            <h3 id="section-title">{{ sections.find((item) => item.id === section)?.label }}</h3>
            <p class="dshl-page-desc">{{ sections.find((item) => item.id === section)?.description }}</p>
          </div>
          <BaButton v-if="section === 'plugins' || section === 'workspaces'" variant="white" size="sm" icon="refresh" :disabled="loadingSection || (section === 'plugins' && !!savingPlugin)" @click="loadSection">刷新</BaButton>
        </header>
        <InstanceConfigs v-if="section === 'config'" ref="config" :id="id" :running="instance.running" />
        <InstanceConversations v-else-if="section === 'sessions'" :id="id" />
        <template v-else>
          <p v-if="loadingSection" class="dshl-note" role="status">正在读取…</p>
          <p v-else-if="sectionError" class="dshl-note is-warn" role="alert">{{ sectionError }}</p>
          <template v-else-if="section === 'plugins'">
            <p v-if="pluginFeedback" class="dshl-note" :class="{ 'is-warn': pluginFeedback.error }" :role="pluginFeedback.error ? 'alert' : 'status'">{{ pluginFeedback.text }}</p>
            <ul v-if="plugins?.length" class="plugin-list">
              <li v-for="plugin in plugins" :key="plugin.name" class="plugin-card">
                <button type="button" class="plugin-open" aria-haspopup="dialog" :aria-label="`查看 ${plugin.title ?? plugin.name} 的详情`" @click="showDetail(plugin.name)">
                  <strong>{{ plugin.title ?? plugin.name }}</strong>
                  <small class="plugin-meta"><span v-if="plugin.title" class="dshl-mono">{{ plugin.name }}</span><span v-if="plugin.version">{{ plugin.version }}</span></small>
                  <span v-if="plugin.description" class="plugin-summary">{{ plugin.description }}</span>
                </button>
                <label class="ba-theme ba-switch plugin-switch">
                  <input type="checkbox" role="switch" :checked="plugin.enabled" :disabled="!!savingPlugin" :aria-label="`启用 ${plugin.title ?? plugin.name}`" @click.prevent="togglePlugin(plugin)" />
                  <span>{{ savingPlugin === plugin.name ? '保存中…' : plugin.enabled ? '已启用' : '未启用' }}</span>
                </label>
              </li>
            </ul>
            <p v-else class="dshl-empty">该实例暂无已安装的 DSH 插件。</p>
          </template>
          <template v-else>
            <ul v-if="workspaces?.length" class="data-list">
              <li v-for="workspace in workspaces" :key="workspace.id">
                <div><strong>{{ workspace.title || '未命名工作区' }}</strong><small class="dshl-mono">{{ workspace.path }}</small></div>
                <span class="dshl-tag">{{ workspace.sessionCount }} 个会话</span>
              </li>
            </ul>
            <p v-else class="dshl-empty">该实例尚未注册工作区。</p>
          </template>
        </template>
      </section>
    </template>
    <BaDialog :open="!!selectedPlugin" title="插件详情" @close="closeDetail">
      <template v-if="selectedPlugin">
        <div class="plugin-detail-head">
          <h3>{{ selectedPlugin.title ?? selectedPlugin.name }}</h3>
          <p class="plugin-meta"><code v-if="selectedPlugin.title">{{ selectedPlugin.name }}</code><span v-if="selectedPlugin.version">{{ selectedPlugin.version }}</span><span>{{ selectedPlugin.enabled ? '已启用' : '未启用' }}</span></p>
        </div>
        <p v-if="selectedPlugin.description" class="plugin-description">{{ selectedPlugin.description }}</p>
        <p v-if="detailLoading" class="dshl-note" role="status">正在读取插件详情…</p>
        <p v-if="detailError" class="dshl-note is-warn" role="alert">{{ detailError }}</p>
        <template v-if="detail">
          <dl v-if="detail.repository || detail.homepage || detail.license" class="plugin-details-meta">
            <template v-for="entry in [{ label: '源码', url: detail.repository }, { label: '主页', url: detail.homepage }]" :key="entry.label">
              <template v-if="entry.url">
                <dt>{{ entry.label }}</dt>
                <dd><a v-if="webUrl(entry.url)" :href="webUrl(entry.url)" @click.prevent="openPluginLink(entry.url)">{{ entry.url }}</a><template v-else>{{ entry.url }}</template></dd>
              </template>
            </template>
            <template v-if="detail.license"><dt>许可证</dt><dd>{{ detail.license }}</dd></template>
          </dl>
          <div v-if="detail.document" class="plugin-document">
            <h4>随包文档</h4>
            <MarkdownPreview :text="detail.document" :plugin="{ id, name: selectedPlugin.name }" />
          </div>
          <p v-else-if="!selectedPlugin.description" class="dshl-note">此插件未提供介绍。</p>
        </template>
      </template>
    </BaDialog>
  </div>
</template>

<style scoped>
.manage { gap: 14px; }
.return { align-self: start; justify-self: start; width: fit-content; color: var(--dshl-link); font-weight: 800; font-size: 0.88rem; }
.manage-head { position: relative; overflow: hidden; padding: 16px 20px; background: var(--dshl-surface-2); border: 1px solid var(--dshl-line); border-left: 4px solid var(--dshl-link); border-radius: 7px; }
.manage-head::after { content: ""; position: absolute; inset: 0 0 0 auto; width: 104px; background: var(--dshl-surface-3); clip-path: polygon(85% 0, 100% 0, 100% 100%, 0 100%); pointer-events: none; }
.manage-head > div { position: relative; z-index: 1; min-width: 0; overflow-wrap: anywhere; }
.eyebrow { margin: 0 0 3px; font-size: 0.74rem; font-weight: 800; color: var(--dshl-link); }
.info { display: flex; flex-wrap: wrap; gap: 3px 14px; }
.sections { display: flex; flex-wrap: wrap; gap: 4px; border-bottom: 1px solid var(--dshl-line-strong); }
.sections button { color: var(--dshl-text); cursor: pointer; background: transparent; border: 0; border-bottom: 3px solid transparent; padding: 9px 12px 7px; font: inherit; font-weight: 800; }
.sections button:hover, .sections button[aria-current] { color: var(--dshl-link); background: var(--dshl-surface-2); }
.sections button[aria-current] { border-bottom-color: var(--dshl-link); }
.panel { display: grid; gap: 12px; min-width: 0; padding: clamp(10px, 3vw, 20px); background: var(--dshl-surface); border-radius: 8px; border: 1px solid var(--dshl-line); }
.section-head { display: flex; flex-wrap: wrap; align-items: start; justify-content: space-between; gap: 8px; }
.section-head h3 { margin: 0 0 3px; }
.data-list { list-style: none; padding: 0; margin: 0; border-top: 1px solid var(--dshl-line); }
.data-list li { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding: 10px 4px; border-bottom: 1px solid var(--dshl-line); }
.data-list li > div { display: grid; min-width: 0; gap: 3px; overflow-wrap: anywhere; }
.data-list small { color: var(--dshl-text-muted); }
.data-list .dshl-tag { flex: none; }
.plugin-list { display: grid; gap: 8px; list-style: none; padding: 0; margin: 0; }
.plugin-card { display: flex; align-items: center; gap: 12px; border: 1px solid var(--dshl-line); border-left: 3px solid var(--dshl-link); border-radius: 7px; background: var(--dshl-surface-2); }
.plugin-open { display: grid; flex: 1; min-width: 0; align-self: stretch; align-content: start; gap: 4px; border: 0; border-radius: 4px; padding: 10px 12px; text-align: start; color: var(--dshl-text); background: transparent; font: inherit; cursor: pointer; overflow-wrap: anywhere; }
.plugin-open:hover, .plugin-open:focus-visible { background: var(--dshl-surface-3); }
.plugin-meta { display: flex; flex-wrap: wrap; align-items: baseline; gap: 3px 10px; color: var(--dshl-text-muted); font-size: 0.8rem; }
.plugin-meta:empty { display: none; }
.plugin-summary { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; overflow: hidden; font-size: 0.88rem; }
.plugin-switch { flex: none; padding-inline-end: 12px; white-space: nowrap; font-size: 0.8rem; }
.plugin-detail-head { overflow-wrap: anywhere; }
.plugin-detail-head h3 { margin: 0 0 4px; }
.plugin-detail-head p, .plugin-description { margin: 0; }
.plugin-description { white-space: pre-wrap; overflow-wrap: anywhere; }
.plugin-details-meta { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 5px 12px; margin: 0; }
.plugin-details-meta dt { font-weight: 700; }
.plugin-details-meta dd { margin: 0; overflow-wrap: anywhere; }
.plugin-document { padding-block-start: 10px; border-top: 1px solid var(--dshl-line); }
.plugin-document > h4 { margin: 0 0 6px; }
@media (max-width: 460px) {
  .plugin-card { flex-direction: column; align-items: stretch; gap: 0; }
  .plugin-switch { align-self: start; padding-inline-start: 12px; }
}
.failure { display: grid; justify-items: start; gap: 8px; }
</style>
