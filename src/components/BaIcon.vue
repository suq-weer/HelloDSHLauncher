<script lang="ts" setup>
/**
 * BA 风格矢量图标。
 *
 * 图标形状按本程序的功能重新画：实例是等距方块，版本是叠层，共享是链条，
 * 模型是带星芒的对话框，日志是文档，设置是推子。统一 24×24 网格、1.8 描边、
 * currentColor 描边 + 半透明填充，交给调用方着色，不写死色值。
 */
import { computed } from "vue";

const props = withDefaults(defineProps<{ name: string; size?: number }>(), { size: 20 });

/** 每个图标是一段 SVG 内部标记。 */
const ICONS: Record<string, string> = {
  /* ── 主功能 ── */
  instance: `<path d="M12 2.6 21 7.4v9.2L12 21.4 3 16.6V7.4z" fill="currentColor" fill-opacity=".16"/><path d="M12 2.6 21 7.4v9.2L12 21.4 3 16.6V7.4z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M3 7.4l9 4.8 9-4.8M12 12.2v9.2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>`,
  version: `<path d="M12 3 21 8l-9 5-9-5z" fill="currentColor" fill-opacity=".16"/><path d="M12 3 21 8l-9 5-9-5z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M3.5 12.2 12 17l8.5-4.8M3.5 16.2 12 21l8.5-4.8" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>`,
  shared: `<path d="M10 7.2 12.2 5a4 4 0 0 1 5.7 5.7l-1.4 1.4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="M14 16.8 11.8 19a4 4 0 0 1-5.7-5.7l1.4-1.4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="m9.4 14.6 5.2-5.2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>`,
  model: `<path d="M4 5.5h16v10.8H10.5L6 20v-3.7H4z" fill="currentColor" fill-opacity=".14"/><path d="M4 5.5h16v10.8H10.5L6 20v-3.7H4z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="m16.2 8.3 1.1 2.2 2.2 1.1-2.2 1.1-1.1 2.2-1.1-2.2-2.2-1.1 2.2-1.1z" fill="currentColor"/>`,
  log: `<path d="M7 3h7l4 4v14H7z" fill="currentColor" fill-opacity=".1"/><path d="M7 3h7l4 4v14H7z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M14 3v4h4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M10 12.5h7M10 16h5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>`,
  settings: `<path d="M4 7h9M18 7h2M4 12h3M12 12h8M4 17h7M16 17h4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="15" cy="7" r="2.2" fill="currentColor"/><circle cx="9" cy="12" r="2.2" fill="currentColor"/><circle cx="13" cy="17" r="2.2" fill="currentColor"/>`,

  /* ── 操作 ── */
  plus: `<path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>`,
  play: `<path d="M8 5.2 18.5 12 8 18.8z" fill="currentColor"/>`,
  stop: `<rect x="6.5" y="6.5" width="11" height="11" rx="1.6" fill="currentColor"/>`,
  open: `<path d="M14 4h6v6M20 4l-8.5 8.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M18 13.5V19a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 19V8A1.5 1.5 0 0 1 5 6.5h5.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>`,
  edit: `<path d="M4 20h4L19.2 8.8 15.2 4.8 4 16z" fill="currentColor" fill-opacity=".1"/><path d="M4 20h4L19.2 8.8 15.2 4.8 4 16z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="m13.8 6.2 4 4" fill="none" stroke="currentColor" stroke-width="1.7"/>`,
  delete: `<path d="M5 7h14M9.5 7V4.8h5V7M7 7l1 13h8l1-13" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.5 11v5.5M13.5 11v5.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>`,
  folder: `<path d="M3 6h6l2 2.6h10V19H3z" fill="currentColor" fill-opacity=".14"/><path d="M3 6h6l2 2.6h10V19H3z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>`,
  history: `<path d="M3.6 12a8.4 8.4 0 1 0 2.9-6.3" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="M3.2 4.4v4.2h4.2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 7.8v4.7l3.2 1.9" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>`,
  refresh: `<path d="M20 12a8 8 0 1 1-2.6-5.9" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/><path d="M20.2 4v4.6h-4.6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>`,
  save: `<path d="M5 4h11l3 3v13H5z" fill="currentColor" fill-opacity=".1"/><path d="M5 4h11l3 3v13H5z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M8 4v6h7V4M8 20v-6h8v6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>`,
  download: `<path d="M12 4v10.5M8 10.6l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M4 19.5h16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>`,
  cloud: `<path d="M7 18.5a4 4 0 0 1-.6-8A5.2 5.2 0 0 1 16.4 9a3.9 3.9 0 0 1 1.1 7.7z" fill="currentColor" fill-opacity=".14"/><path d="M7 18.5a4 4 0 0 1-.6-8A5.2 5.2 0 0 1 16.4 9a3.9 3.9 0 0 1 1.1 7.7z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>`,
  close: `<path d="m6.5 6.5 11 11M17.5 6.5l-11 11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>`,
  chevron: `<path d="m8 10 4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>`,
  check: `<path d="m4.5 12.5 4.8 5L19.5 6.5" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>`,
  warn: `<path d="M12 4.2 21 19.5H3z" fill="currentColor" fill-opacity=".14"/><path d="M12 4.2 21 19.5H3z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M12 10v4" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/><circle cx="12" cy="16.8" r="1" fill="currentColor"/>`,
  pause: `<path d="M9 5v14M15 5v14" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>`,
  copy: `<path d="M9 9h10v10H9z" fill="currentColor" fill-opacity=".1"/><path d="M9 9h10v10H9z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M5 15V5h10" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>`,
};

const body = computed(() => ICONS[props.name] ?? "");
</script>

<template>
  <svg
    class="ba-ico"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    aria-hidden="true"
    focusable="false"
    v-html="body"
  />
</template>

<style scoped>
.ba-ico {
  flex: none;
  display: block;
}
</style>
