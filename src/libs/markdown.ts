import MarkdownIt from "markdown-it";
import DOMPurify from "dompurify";
import { footnote } from "@mdit/plugin-footnote";
import { tasklist } from "@mdit/plugin-tasklist";
import { tex } from "@mdit/plugin-tex";
import katex from "katex";
import { createCssVariablesTheme, createHighlighterCoreSync } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import typescript from "@shikijs/langs/typescript";
import javascript from "@shikijs/langs/javascript";
import shellscript from "@shikijs/langs/shellscript";
import json from "@shikijs/langs/json";
import python from "@shikijs/langs/python";
import yaml from "@shikijs/langs/yaml";
import rust from "@shikijs/langs/rust";

let highlighter: ReturnType<typeof createHighlighterCoreSync> | undefined;
const theme = createCssVariablesTheme({ name: "launcher-md", variablePrefix: "--md-code-" });

export function markdownWebLink(value: string) {
  if (!/^https?:\/\//i.test(value)) return null;
  try {
    const url = new URL(value);
    return !url.username && !url.password ? url.href : null;
  } catch { return null; }
}

function highlight(code: string, info: string) {
  // Fall back to plain escaped code for long tool output or unknown languages.
  const lang = info.toLowerCase();
  if (!/^[a-z][a-z0-9+-]*$/.test(lang) || code.length > 24000) return "";
  try {
    highlighter ??= createHighlighterCoreSync({
      themes: [theme], langs: [typescript, javascript, shellscript, json, python, yaml, rust],
      engine: createJavaScriptRegexEngine(),
    });
    if (highlighter.getLoadedLanguages().includes(lang)) {
      return highlighter.codeToHtml(code, { lang, theme: "launcher-md" });
    }
  } catch { /* Use markdown-it's escaped code block. */ }
  return "";
}

function createRenderer(html: boolean) {
  const md = new MarkdownIt({ html, linkify: true, breaks: true, highlight });
  md.use(tasklist).use(footnote).use(tex, {
    delimiters: "all", mathFence: true,
    render(source, displayMode) {
      if (source.length <= 8000) {
        try {
          return katex.renderToString(source, { displayMode, trust: false, maxExpand: 200, maxSize: 20 });
        } catch { /* Currency or malformed math should remain legible. */ }
      }
      const escaped = md.utils.escapeHtml(source);
      return displayMode ? `<pre>${escaped}</pre>` : `$${escaped}$`;
    },
  });

  md.renderer.rules.link_open = (tokens, i, options, _env, renderer) => {
    const token = tokens[i];
    const href = String(token.attrGet("href") ?? "");
    const external = markdownWebLink(href);
    if (external) {
      token.attrSet("href", external);
      token.attrSet("target", "_blank");
      token.attrSet("rel", "noopener noreferrer");
    } else if (!href.startsWith("#")) {
      // Relative, file and custom-scheme links must never navigate the launcher.
      token.attrs = token.attrs?.filter(([name]) => name !== "href") ?? null;
    }
    return renderer.renderToken(tokens, i, options);
  };

  md.renderer.rules.image = (tokens, i, options, env, renderer) => {
    const token = tokens[i];
    const alt = renderer.renderInlineAsText(token.children ?? [], options, env);
    const src = String(token.attrGet("src") ?? "");
    const path = env?.packageImages ? packageImagePath(src) : null;
    // Package assets replace placeholders via IPC, not a browser URL.
    return `<span class="md-image"${path ? ` data-package-image="${md.utils.escapeHtml(path)}"` : ""}>${md.utils.escapeHtml(alt || "图片未加载")}</span>`;
  };

  if (html) {
    for (const rule of ["fence", "math_block", "math_inline"]) {
      const render = md.renderer.rules[rule]!;
      md.renderer.rules[rule] = (tokens, i, options, env, renderer) => {
        // Preserve internal KaTeX/Shiki styles and MathML without allowing raw HTML styles.
        const generated = env?.generated as Map<string, string>;
        const key = `${env?.nonce}-${generated.size}`;
        generated.set(key, render(tokens, i, options, env, renderer));
        return `<span data-md-generated="${key}"></span>`;
      };
    }
    for (const rule of ["th_open", "td_open"]) {
      md.renderer.rules[rule] = (tokens, i, options, _env, renderer) => {
        const align = /^text-align:(left|right|center)$/.exec(String(tokens[i].attrGet("style")))?.[1];
        if (align) tokens[i].attrSet("align", align);
        return renderer.renderToken(tokens, i, options);
      };
    }
  }
  return md;
}

function packageImagePath(src: string) {
  try {
    const path = decodeURIComponent(src.trim());
    return path && !/^\/|[\\:?#\u0000-\u001f\u007f]/.test(path) ? path : null;
  } catch { return null; }
}

const chatMarkdown = createRenderer(false);
const pluginMarkdown = createRenderer(true);

const documentTags = `a abbr b blockquote br caption cite code col colgroup dd del details dfn div dl dt em h1 h2 h3 h4 h5 h6 hr i img input kbd li mark ol p pre q s samp section small span strong sub summary sup table tbody td th thead tfoot tr u ul var`.split(" ");
const documentAttributes = `align alt checked class colspan data-md-generated data-package-image disabled height href id open reversed rowspan scope start title type width`.split(" ");
const markdownClass = /^(?:md-image|task-list-(?:container|item|item-label|item-checkbox)|footnotes?(?:-(?:ref|backref|anchor|sep|list|item))?)$/;

function renderPluginDocument(text: string) {
  if (!DOMPurify.isSupported) return chatMarkdown.render(text, { packageImages: true });
  const generated = new Map<string, string>();
  const nonce = crypto.getRandomValues(new Uint32Array(4)).join("-");
  // A template's inert document neither activates elements nor loads their resources.
  const template = document.createElement("template");
  template.innerHTML = pluginMarkdown.render(text, { packageImages: true, generated, nonce });
  const body = template.content.ownerDocument.createElement("div");
  body.append(template.content);
  const sources = new Map(Array.from(body.querySelectorAll("img"), (img) => [img, img.getAttribute("src")]));
  DOMPurify.sanitize(body, {
    IN_PLACE: true,
    ALLOWED_TAGS: documentTags,
    ALLOWED_ATTR: documentAttributes,
    ALLOW_DATA_ATTR: false,
    ALLOW_ARIA_ATTR: false,
    SANITIZE_NAMED_PROPS: true,
    FORBID_TAGS: ["audio", "base", "button", "embed", "form", "iframe", "link", "meta", "object", "select", "textarea", "video"],
  });

  for (const element of body.querySelectorAll("[class]")) {
    const classes = Array.from(element.classList).filter((name) => markdownClass.test(name));
    if (classes.length) element.className = classes.join(" ");
    else element.removeAttribute("class");
  }
  for (const input of body.querySelectorAll("input")) {
    if (input.type !== "checkbox") input.remove();
    else input.disabled = true;
  }
  for (const anchor of body.querySelectorAll<HTMLAnchorElement>("a[href]")) {
    const href = anchor.getAttribute("href")!;
    const url = markdownWebLink(href);
    if (url) {
      anchor.href = url;
      anchor.target = "_blank";
      anchor.rel = "noopener noreferrer";
    } else if (href.startsWith("#") && href.length > 1) {
      // Match DOMPurify's namespacing of user-controlled IDs.
      anchor.setAttribute("href", `#user-content-${href.slice(1)}`);
    } else {
      anchor.removeAttribute("href");
    }
  }
  for (const img of body.querySelectorAll("img")) {
    const placeholder = body.ownerDocument.createElement("span");
    placeholder.className = "md-image";
    placeholder.textContent = img.alt || "图片未加载";
    const path = packageImagePath(sources.get(img) ?? "");
    if (path) placeholder.dataset.packageImage = path;
    for (const attr of ["width", "height"]) {
      const dimension = img.getAttribute(attr);
      if (dimension && /^[1-9]\d{0,3}$/.test(dimension)) placeholder.setAttribute(`data-image-${attr}`, dimension);
    }
    img.replaceWith(placeholder);
  }
  for (const marker of body.querySelectorAll("span[data-md-generated]")) {
    const key = marker.getAttribute("data-md-generated")!;
    const fragment = generated.get(key);
    if (fragment === undefined) {
      marker.removeAttribute("data-md-generated");
      continue;
    }
    generated.delete(key);
    template.innerHTML = fragment;
    marker.replaceWith(template.content);
  }
  return body.innerHTML;
}

export const renderMarkdown = (text: string, packageImages: boolean) => packageImages
  ? renderPluginDocument(text)
  : chatMarkdown.render(text, { packageImages: false });
