<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import BaButton from "./BaButton.vue";
import ConfigFields from "./ConfigFields.vue";
import { replaceVisualField, visualFields, type VisualField } from "../libs/config-visual";
import { errorMessage, listInstanceConfigs, readInstanceConfig, saveInstanceConfig } from "../libs/ipc";
import type { ConfigDocument, ConfigFile, ConfigView } from "../types";

const props = defineProps<{ id: string; running: boolean }>();
const files = ref<ConfigFile[]>([]);
const selected = ref("");
const doc = ref<ConfigDocument | null>(null);
const draft = ref("");
const loading = ref(false);
const saving = ref(false);
const error = ref("");
const saved = ref(false);
const mode = ref<"visual" | "source">("visual");
const file = computed(() => files.value.find((row) => row.key === selected.value));
const dirty = computed(() => !!doc.value && draft.value !== doc.value.text);
const editable = computed(() => !!file.value?.editable && !saving.value);

function readonlyField(view: ConfigView, label: string): VisualField {
  if (view.kind === "map") return { label, kind: "map", children: view.value.map(({ key, value }) => readonlyField(value, key)) };
  if (view.kind === "seq") return { label, kind: "seq", children: view.value.map((value, index) => readonlyField(value, `[${index}]`)) };
  return { label, kind: view.kind, text: String(view.value) };
}
const fields = computed(() => {
  if (mode.value !== "visual" || !doc.value) return null;
  if (doc.value.format === "yaml") return visualFields(draft.value);
  const root = readonlyField(doc.value.view, "根节点");
  return root.kind === "map" ? root.children! : [root];
});

function mayDiscard() {
  return !saving.value && (!dirty.value || window.confirm("放弃尚未保存的配置修改？"));
}
defineExpose({ mayDiscard });

async function load(key = selected.value, refresh = false) {
  if (loading.value || !mayDiscard()) return;
  loading.value = true;
  error.value = "";
  saved.value = false;
  doc.value = null;
  draft.value = "";
  try {
    if (refresh || !files.value.length) files.value = await listInstanceConfigs(props.id);
    selected.value = key || files.value[0]?.key || "";
    if (selected.value) {
      const next = await readInstanceConfig(props.id, selected.value);
      doc.value = next;
      draft.value = next.text;
      mode.value = next.format === "yaml" && !next.text.trim() ? "source" : "visual";
    }
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

function edit(field: VisualField, value: string, input: HTMLInputElement) {
  try {
    draft.value = replaceVisualField(draft.value, field, value);
    error.value = "";
    saved.value = false;
  } catch (cause) {
    input.value = field.text ?? "";
    error.value = errorMessage(cause);
  }
}

async function save() {
  if (!doc.value || !editable.value || !dirty.value) return;
  saving.value = true;
  error.value = "";
  try {
    const next = await saveInstanceConfig(props.id, selected.value, doc.value.revision, draft.value);
    doc.value = next;
    draft.value = next.text;
    if (file.value) file.value.exists = true;
    saved.value = true;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    saving.value = false;
  }
}

onMounted(() => load());
</script>

<template>
  <div class="editor" :aria-busy="loading || saving">
    <p class="hint">在可视化视图中修改已有的普通字段；新增字段、调整结构或编辑表达式，请切换到原文。插件清单仅供查看，不显示凭据文件。</p>
    <div class="toolbar">
      <label>配置文件
        <select :value="selected" :disabled="loading || saving" @change="(event) => { const select = event.target as HTMLSelectElement; const key = select.value; select.value = selected; void load(key); }">
          <option v-for="item in files" :key="item.key" :value="item.key">{{ item.label }}{{ item.exists ? '' : '（未创建）' }}</option>
        </select>
      </label>
      <BaButton variant="white" size="sm" icon="refresh" :disabled="loading || saving" @click="load(selected, true)">重新读取</BaButton>
    </div>
    <p v-if="error" class="dshl-note is-warn" role="alert">{{ error }}</p>
    <p v-if="loading" class="dshl-note" role="status">正在读取配置…</p>
    <template v-else-if="doc && file">
      <div class="toolbar mode">
        <button type="button" :aria-pressed="mode === 'visual'" @click="mode = 'visual'">可视化</button>
        <button type="button" :aria-pressed="mode === 'source'" @click="mode = 'source'">原文</button>
        <span class="dshl-tag">{{ doc.format.toUpperCase() }} · {{ file.editable ? doc.exists ? '可编辑' : '未创建' : '只读' }}</span>
      </div>
      <textarea v-if="mode === 'source'" v-model="draft" aria-label="配置原文" class="dshl-mono" spellcheck="false" :readonly="!editable" @input="saved = false" />
      <div v-else-if="fields?.length" class="tree"><ConfigFields :fields="fields" :editable="editable" @edit="edit" /></div>
      <div v-else class="dshl-empty">
        <p>{{ fields ? '暂无可视化字段。' : '当前原文无法显示为配置树。' }}</p>
        <BaButton variant="secondary" size="sm" @click="mode = 'source'">切换到原文</BaButton>
      </div>
      <div v-if="file.editable" class="toolbar save">
        <span role="status" class="hint">{{ dirty ? '有未保存的修改' : saved ? '已保存' : '修改后需手动保存' }}</span>
        <BaButton icon="check" :loading="saving" :disabled="!dirty || saving" @click="save">保存配置</BaButton>
      </div>
      <p v-if="file.editable && running" class="hint">实例正在运行。保存只更新本地文件；若配置未生效，请重启实例。</p>
    </template>
  </div>
</template>

<style scoped>
.editor { display: grid; gap: 12px; }
.toolbar { display: flex; align-items: end; flex-wrap: wrap; gap: 8px; }
.toolbar label { display: grid; gap: 4px; min-width: 0; font-size: 0.82rem; font-weight: 700; }
.hint { margin: 0; color: var(--dshl-text-muted); font-size: 0.84rem; line-height: 1.6; }
select, textarea, .mode button { padding: 9px 10px; color: var(--dshl-text); background: var(--dshl-surface-2); border: 1px solid var(--dshl-line-strong); border-radius: 6px; }
select { font: inherit; max-width: 100%; }
.mode button { font: inherit; cursor: pointer; }
.mode button[aria-pressed='true'] { border-color: var(--dshl-link); color: var(--dshl-link); font-weight: 800; }
.mode .dshl-tag { margin: auto 0 auto 5px; }
textarea { min-height: 280px; width: 100%; resize: vertical; line-height: 1.6; tab-size: 2; }
.tree { background: var(--dshl-surface-soft); border: 1px solid var(--dshl-line); border-radius: 7px; padding: 6px; }
.save { justify-content: space-between; align-items: center; }
</style>
