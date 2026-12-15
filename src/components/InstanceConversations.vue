<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import BaButton from "./BaButton.vue";
import ConversationTrace from "./ConversationTrace.vue";
import { listInstanceConversations } from "../libs/ipc";
import { useContinuousList } from "../libs/useContinuousList";
import type { InstanceSessionRow } from "../types";

const props = defineProps<{ id: string }>();
const draft = ref("");
const query = ref("");
const current = ref<InstanceSessionRow>();
const listEl = ref<HTMLUListElement | null>(null);
const { items: sessions, total, loaded, loading, error, hasMore, setSentinel, reset, load } = useContinuousList(async (offset) => {
  const page = await listInstanceConversations(props.id, query.value, offset);
  return { ...page, items: page.sessions };
});
const dateFormat = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "short" });
function date(ms: number) {
  return ms > 0 && ms <= 8.64e15 ? dateFormat.format(ms) : "";
}

function open(row: InstanceSessionRow) {
  current.value = row;
}

function back() {
  const id = current.value?.id;
  current.value = undefined;
  void nextTick(() => {
    const row = listEl.value?.querySelector<HTMLButtonElement>(`[data-session="${CSS.escape(id ?? "")}"]`);
    row?.focus();
  });
}

function search() {
  query.value = draft.value.trim();
  void reset();
}

watch(() => props.id, () => {
  current.value = undefined;
  query.value = draft.value = "";
  void reset();
}, { immediate: true });
</script>

<template>
  <div class="records">
    <template v-if="current">
      <div class="bar">
        <BaButton variant="white" size="sm" @click="back">‹ 返回会话列表</BaButton>
        <span class="dshl-tag">只读</span>
      </div>
      <div class="session-heading">
        <h4>{{ current.title }}</h4>
        <span class="dshl-mono">{{ current.cwd }}</span>
      </div>
      <ConversationTrace :id="id" :session="current" />
    </template>
    <template v-else>
      <form class="bar" @submit.prevent="search">
        <input v-model="draft" type="search" placeholder="搜索标题或对话正文" aria-label="搜索标题或对话正文" maxlength="200" />
        <BaButton type="submit" :disabled="loading" size="sm">搜索</BaButton>
        <BaButton v-if="query" variant="white" size="sm" :disabled="loading" @click="draft = ''; search()">清除搜索</BaButton>
      </form>
      <ul v-if="sessions.length" ref="listEl" class="rows sessions">
        <li v-for="row in sessions" :key="row.id">
          <button type="button" :data-session="row.id" @click="open(row)">
            <strong>{{ row.title }}</strong><time>{{ date(row.createdAt) }}</time>
            <span v-if="row.preview && row.preview !== row.title" class="preview">{{ row.preview }}</span>
            <span v-if="row.cwd" class="cwd dshl-mono">{{ row.cwd }}</span>
          </button>
        </li>
      </ul>
      <p v-else-if="loaded" class="dshl-empty">{{ query ? '未找到匹配的对话。' : '该实例还没有可读取的对话记录。' }}</p>
      <div v-if="sessions.length" :ref="setSentinel" class="bar session-more">
        <span role="status">已载入 {{ sessions.length }} / {{ total }} 个会话</span>
        <BaButton v-if="hasMore && !error" variant="outline" size="sm" :disabled="loading" @click="load">继续加载</BaButton>
      </div>
      <p v-if="loading" class="dshl-note" role="status" aria-busy="true">正在读取本地会话索引…</p>
      <div v-if="!current && error" class="error">
        <p class="dshl-note is-warn" role="alert">{{ error }}</p>
        <BaButton variant="white" size="sm" @click="load">重试</BaButton>
      </div>
    </template>
  </div>
</template>

<style scoped>
.records { display: grid; gap: 12px; min-width: 0; }
.bar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
input { flex: 1 1 200px; max-width: 440px; min-width: 0; padding: 8px 10px; border-radius: 6px; border: 1px solid var(--dshl-line-strong); background: var(--dshl-surface-2); color: var(--dshl-text); font: inherit; }
input::placeholder, time, .preview, .cwd, .session-heading span { color: var(--dshl-text-muted); }
.rows { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
.sessions button { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 4px 10px; width: 100%; padding: 12px; border: 1px solid var(--dshl-line); border-inline-start: 3px solid var(--dshl-cyan); border-radius: 8px; background: transparent; color: var(--dshl-text); text-align: left; cursor: pointer; font: inherit; }
.sessions button:hover { border-color: var(--dshl-line-hover); border-inline-start-color: var(--dshl-cyan); }
.sessions button:focus-visible, input:focus-visible { outline: 2px solid var(--dshl-focus); outline-offset: 2px; }
.sessions strong, .session-heading { overflow-wrap: anywhere; min-width: 0; }
.cwd, .preview { grid-column: 1 / -1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
time, .cwd, .preview, .session-heading span { font-size: 0.82rem; }
.session-heading { display: grid; gap: 2px; }
.session-heading h4 { margin: 0; }
.session-more { justify-content: center; min-height: 36px; font-size: 0.85rem; color: var(--dshl-text-muted); }
.error { display: grid; justify-items: start; gap: 8px; }
</style>
