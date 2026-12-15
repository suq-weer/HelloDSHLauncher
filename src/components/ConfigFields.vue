<script setup lang="ts">
import type { VisualField } from "../libs/config-visual";

defineProps<{ fields: VisualField[]; editable: boolean; nested?: boolean }>();
const emit = defineEmits<{ edit: [field: VisualField, value: string, input: HTMLInputElement] }>();
const labels = { str: "文本", number: "数字", bool: "布尔", null: "空值", raw: "引用 / 标签" };
function edit(field: VisualField, event: Event) {
  const input = event.target as HTMLInputElement;
  emit("edit", field, field.kind === "bool" ? String(input.checked) : input.value, input);
}
</script>

<template>
  <ul :class="{ nested }">
    <li v-for="(field, index) in fields" :key="`${index}:${field.label}`">
      <details v-if="field.children" :open="nested ? undefined : true">
        <summary><strong>{{ field.label }}</strong> <small>{{ field.kind === 'map' ? '对象' : '列表' }} · {{ field.children.length }}</small></summary>
        <ConfigFields :fields="field.children" :editable="editable" nested @edit="(f, value, input) => emit('edit', f, value, input)" />
      </details>
      <label v-else-if="field.kind !== 'map' && field.kind !== 'seq'" class="field">
        <span><strong>{{ field.label }}</strong> <small>{{ labels[field.kind] }}</small></span>
        <input v-if="editable && field.range && field.kind === 'bool'" type="checkbox" :checked="field.text === 'true'" @change="edit(field, $event)" />
        <input v-else-if="editable && field.range" class="value" type="text" :value="field.text" spellcheck="false" @change="edit(field, $event)" />
        <code v-else>{{ field.text }}</code>
      </label>
    </li>
  </ul>
</template>

<style scoped>
ul { display: grid; gap: 4px; list-style: none; margin: 0; padding: 0; }
.nested { margin: 0 0 4px 10px; padding-left: 9px; border-left: 1px solid var(--dshl-line-strong); }
li { min-width: 0; }
summary, .field { padding: 7px 9px; border-radius: 5px; overflow-wrap: anywhere; }
summary { cursor: pointer; background: var(--dshl-surface-2); }
summary:hover { background: var(--dshl-surface-3); }
.field { display: grid; grid-template-columns: minmax(85px, 2fr) minmax(0, 3fr); align-items: center; gap: 6px 10px; }
small { color: var(--dshl-text-muted); font-size: 0.75rem; }
.value { width: 100%; min-width: 0; padding: 6px 8px; font: inherit; background: var(--dshl-surface); color: var(--dshl-text); border: 1px solid var(--dshl-line-strong); border-radius: 5px; }
code { white-space: pre-wrap; }
input[type='checkbox'] { justify-self: start; accent-color: var(--dshl-link); width: 18px; height: 18px; }
</style>
