<script setup lang="ts">
import { computed, ref, watchPostEffect } from "vue";
import { openUrl, readInstancePluginImage } from "../libs/ipc";
import { markdownWebLink, renderMarkdown } from "../libs/markdown";
import "katex/dist/katex.min.css";

const props = defineProps<{ text: string; plugin?: { id: string; name: string } }>();
const root = ref<HTMLElement>();
const linkError = ref(false);
const html = computed(() => {
  try { return renderMarkdown(props.text, !!props.plugin); }
  catch { return null; }
});

watchPostEffect((cleanup) => {
  if (html.value == null || !root.value || !props.plugin) return;
  const host = root.value;
  const { id, name } = props.plugin;
  const placeholders = host.querySelectorAll<HTMLElement>("[data-package-image]");
  const paths = new Map<string, HTMLElement[]>();
  for (const placeholder of placeholders) {
    const path = placeholder.dataset.packageImage!;
    if (paths.has(path)) paths.get(path)!.push(placeholder);
    else if (paths.size < 12) paths.set(path, [placeholder]);
  }
  let active = true;
  cleanup(() => { active = false; });
  void (async () => {
    for (const [path, targets] of paths) {
      if (!active) return;
      try {
        const data = await readInstancePluginImage(id, name, path);
        if (!active || !data || !/^data:image\/(?:png|jpeg|gif|webp|svg\+xml|bmp|x-icon|vnd\.microsoft\.icon|avif);base64,/.test(data)) continue;
        for (const target of targets) {
          if (!host.contains(target)) continue;
          const image = document.createElement("img");
          image.alt = target.textContent ?? "";
          image.decoding = "async";
          if (target.dataset.imageWidth) image.width = Number(target.dataset.imageWidth);
          if (target.dataset.imageHeight) image.height = Number(target.dataset.imageHeight);
          image.src = data;
          target.replaceChildren(image);
        }
      } catch { /* Missing, oversized and rejected images keep their alt text. */ }
    }
  })();
});

async function followLink(event: MouseEvent) {
  const anchor = event.target instanceof Element ? event.target.closest("a[href]") : null;
  if (!anchor) return;
  event.preventDefault();
  linkError.value = false;
  const href = anchor.getAttribute("href") ?? "";
  if (href.startsWith("#")) {
    const id = href.slice(1);
    const target = root.value?.querySelectorAll<HTMLElement>("[id]");
    if (target) Array.from(target).find((node) => node.id === id)?.scrollIntoView({ block: "nearest" });
    return;
  }
  const url = markdownWebLink(href);
  if (url) {
    try { await openUrl(url); }
    catch { linkError.value = true; }
  }
}
</script>

<template>
  <div class="markdown-preview">
    <div v-if="html !== null" ref="root" class="md-body" @click="followLink" @auxclick="followLink" v-html="html" />
    <pre v-else class="md-fallback">{{ text }}</pre>
    <p v-if="linkError" role="status" class="md-status">无法打开该链接。</p>
  </div>
</template>

<style scoped>
.markdown-preview {
  min-width: 0;
  max-width: 100%;
  user-select: text;
  overflow-wrap: anywhere;
  font-size: .88rem;
  line-height: 1.65;
  white-space: normal;
  --md-code-foreground: var(--dshl-text);
  --md-code-background: transparent;
  --md-code-token-comment: var(--dshl-text-muted);
  --md-code-token-constant: #884116;
  --md-code-token-string: #245e42;
  --md-code-token-keyword: #6143a1;
  --md-code-token-function: #135d91;
  --md-code-token-parameter: var(--dshl-text);
  --md-code-token-string-expression: var(--md-code-token-string);
  --md-code-token-punctuation: var(--dshl-text-muted);
  --md-code-token-link: var(--dshl-link);
}
html[data-theme="dark"] .markdown-preview {
  --md-code-token-constant: #ffbd8e;
  --md-code-token-string: #a1d9b4;
  --md-code-token-keyword: #d1b7ff;
  --md-code-token-function: #a1d9ff;
}
.md-body :deep(:is(p, ul, ol, blockquote, pre, table, hr)) { margin-block: .7em; }
.md-body :deep(:is(ul, ol)) { padding-inline-start: 1.65em; }
.md-body :deep(:is(h1, h2, h3, h4, h5, h6)) { margin-block: 1em .45em; line-height: 1.32; }
.md-body :deep(h1) { font-size: 1.35em; }
.md-body :deep(h2) { font-size: 1.22em; }
.md-body :deep(:is(h3, h4, h5, h6)) { font-size: 1.07em; }
.md-body :deep(blockquote) { margin-inline: 0; padding-inline: .8em; border-inline-start: 3px solid var(--dshl-line-hover); color: var(--dshl-text-muted); }
.md-body :deep(a[href]) { color: var(--dshl-link); text-decoration: underline; }
.md-body :deep(hr) { border: 0; border-block-start: 1px solid var(--dshl-line); }
.md-body :deep(pre), .md-fallback {
  background: var(--dshl-surface-2) !important;
  border: 1px solid var(--dshl-line);
  border-radius: 6px;
  overflow-x: auto;
  padding: .6em .75em;
  font-size: .91em;
}
.md-body :deep(:not(pre) > code) { background: var(--dshl-surface-2); padding: .1em .25em; border-radius: 3px; }
.md-fallback { white-space: pre-wrap; }
.md-body :deep(table) { display: block; overflow-x: auto; border-collapse: collapse; }
.md-body :deep(:is(th, td)) { border: 1px solid var(--dshl-line); padding: .27em .65em; overflow-wrap: normal; }
.md-body :deep(th) { background: var(--dshl-surface-2); }
.md-body :deep(.katex-display) { overflow: auto hidden; padding-block: .2em; }
.md-body :deep(.md-image) { color: var(--dshl-text-muted); }
.md-body :deep(img) { max-width: 100%; height: auto; vertical-align: middle; }
.md-body :deep(details) { margin-block: .7em; padding: .45em .7em; border: 1px solid var(--dshl-line); border-radius: 6px; }
.md-body :deep(summary) { cursor: pointer; font-weight: 600; }
.md-body > :deep(:first-child) { margin-block-start: 0; }
.md-body > :deep(:last-child) { margin-block-end: 0; }
.md-status { color: var(--dshl-text-muted); }
</style>
