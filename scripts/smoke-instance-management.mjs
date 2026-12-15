// Run after `pnpm build`: node scripts/smoke-instance-management.mjs
// Serves the production bundle on an ephemeral loopback port with in-memory Tauri fixtures.
import { spawn } from "node:child_process";
import { mkdtempDisposable, readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname } from "node:path";
import { fileURLToPath } from "node:url";

async function fixture(nativeScroll) {
  const calls = [];
  const instance = {
    id: "test", name: "测试实例", config: { version: "0.3.0", profile: "web" },
    versionReady: true, running: false, home: "/fixture/test/home", workspace: "/fixture/test/workspace",
  };
  const sessions = [
    { id: "session-1", title: "示例会话", cwd: "/fixture", preview: "示例标题", createdAt: 1 },
    { id: "session-2", title: "第二条会话", cwd: "/fixture", preview: "第二段预览", createdAt: 2 },
    { id: "session-3", title: "第三条会话", cwd: "/fixture", preview: "第三段预览", createdAt: 3 },
  ];
  const session = sessions[0];
  const file = { key: "cordis.patch.yml", label: "实例配置", format: "yaml", exists: true, editable: true };
  const text = '# preserve me\nname: old # inline\nenabled: true\nvalue: &shared 4\nreference: *shared\n';
  let doc = { ...file, text, revision: "first", view: { kind: "null", value: null } };
  const sessionRequests = [];
  const traceRequests = [];
  const pluginDetailRequests = [];
  const pluginImageRequests = [];
  const pluginImageData =
    "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxNiIgaGVpZ2h0PSIxNiI+PHJlY3Qgd2lkdGg9IjE2IiBoZWlnaHQ9IjE2IiBmaWxsPSIjMzhiZGY4Ii8+PC9zdmc+";
  const pluginMarkdown = [
    "# 插件文档标题",
    "",
    "| 列 | 值 |",
    "| :---: | --- |",
    "| 表格 | 已渲染 |",
    "",
    "- [x] 已完成任务",
    "- [ ] 未完成任务",
    "",
    "~~删除线~~ 与 **粗体**",
    "",
    "```ts",
    "const answer = 42;",
    "console.log(answer);",
    "```",
    "",
    "行内公式 $a^2 + b^2 = c^2$。",
    "",
    "$$",
    "\\int_0^1 x^2 \\, dx = \\frac{1}{3}",
    "$$",
    "",
    "![包内图标](assets/icon.svg)",
    "",
    "![远端图片](https://example.invalid/remote.png)",
    "",
    '<details><summary>展开说明</summary>',
    "",
    "**折叠内的 Markdown**，按 <kbd>Enter</kbd>。",
    "",
    "</details>",
    "",
    '<p align="center" style="color: red" onclick="__docHandler()"><img src="assets/icon.svg" alt="包内 HTML 图标" width="16">居中插图</p>',
    "",
    '<a id="html-section"></a><a href="#html-section">跳到说明</a>',
    "",
    '[脚注引用][^fixture]',
    "",
    '[^fixture]: 脚注正文',
    "",
    "<script>alert('plugin-xss')</script>",
    '<img src="https://example.invalid/raw.png" srcset="https://example.invalid/raw2.png 2x" alt="raw-html">',
    "",
    '<iframe src="https://example.invalid/frame"></iframe>',
    "",
    '<a href="file:///invalid" ping="https://example.invalid/ping">文件链接</a> <a href="https://example.invalid/site">网页链接</a>',
    "",
    '```html',
    '<details>HTML 代码示例</details>',
    '```',
  ].join("\n");
  const traceMarkdown = [
    "工具标记 <script>fixture</script> 交集词",
    "<details><summary>对话不解析 HTML</summary></details>",
    "",
    "| 列 | 值 |",
    "| --- | --- |",
    "| 轨迹 | 表格 |",
    "",
    "- [x] 已确认",
    "- [ ] 待确认",
    "",
    "~~旧内容~~ 与 **强调**",
    "",
    "```ts",
    "const trace = 1;",
    "```",
    "",
    "行内 $x^2$ 公式。",
    "",
    "$$",
    "\\sum_{i=1}^n i = \\frac{n(n+1)}{2}",
    "$$",
    "",
    "![远端轨迹图](https://example.invalid/trace.png)",
  ].join("\n");
  const trace = [
    ["context", "user/message", "agent-instructions", "注入说明", null],
    ["user", "user/message", "user", "我发出的消息 交集词", null],
    ["assistant", "assistant/message", "model", "关键词：仅供查看", "fixture-model"],
    ["toolResult", "tool/result", "tool", traceMarkdown, "fixture-tool"],
    ["lifecycle", "turn/end", null, "会话步骤结束 交集词", null],
  ].map(([kind, eventType, source, content, label], index) => ({
    index: index + 1, seq: index, time: 1700000000000 + index * 200, kind, eventType, source, label, content,
    contentTruncated: false, shadowed: index === 0, turn: 1, step: kind === "assistant" || kind === "toolResult" ? 2 : null,
    durationMs: kind === "assistant" ? 200 : null, firstTokenMs: kind === "assistant" ? 30 : null,
    tokenCount: kind === "assistant" ? 8 : null, status: kind === "toolResult" ? "completed" : null,
    raw: JSON.stringify({ seq: index, type: eventType, data: { content } }), rawTruncated: false,
  }));

  // Pin the light baseline so the smoke test is independent of the host color scheme.
  localStorage.setItem("dshl.theme", "light");

  // Capture continuous-load observers so the test can simulate an explicit sentinel crossing.
  const observers = new Set();
  class MockIntersectionObserver {
    constructor(callback) { this.callback = callback; this.targets = new Set(); this.active = true; observers.add(this); }
    observe(target) { this.targets.add(target); }
    unobserve(target) { this.targets.delete(target); }
    disconnect() { this.active = false; this.targets.clear(); observers.delete(this); }
    takeRecords() { return []; }
  }
  if (!nativeScroll) window.IntersectionObserver = MockIntersectionObserver;

  window.__TAURI_INTERNALS__ = {
    transformCallback: () => 0,
    async invoke(cmd, args = {}) {
      calls.push(cmd);
      switch (cmd) {
        case "plugin:event|listen": return 0;
        case "list_running_sessions": return [];
        case "list_instances": return [instance];
        case "get_versions_view": return { installed: [] };
        case "check_sandbox": return false;
        case "get_instance": return instance;
        case "list_instance_plugins": return [{ name: "fixture-plugin", version: "1.0.0", enabled: true }];
        case "read_instance_plugin": {
          pluginDetailRequests.push({ ...args });
          return { document: pluginMarkdown, repository: null, homepage: null, license: "MIT" };
        }
        case "read_instance_plugin_image": {
          pluginImageRequests.push({ ...args });
          return args.path === "assets/icon.svg" ? pluginImageData : null;
        }
        case "list_instance_configs": return [file];
        case "read_instance_config": return { ...doc };
        case "save_instance_config":
          if (args.revision !== doc.revision) throw new Error("stale revision");
          doc = { ...doc, text: args.text, revision: "saved" };
          return { ...doc };
        case "get_settings":
          return { registry: "https://registry.npmjs.org/", nodePath: null, defaultSandbox: false, defaultShareCredentials: false };
        case "check_health":
          return { items: [], ready: true };
        case "log_path":
          return "/fixture/logs/launcher.log";
        case "list_instance_conversations": {
          sessionRequests.push({ ...args });
          const matched = !args.query
            ? sessions
            : args.query === "关键词"
              ? sessions.slice(0, 2)
              : sessions.filter((row) => `${row.title}\n${row.preview}`.includes(args.query));
          const offset = args.offset || 0;
          const pageSize = 2;
          const page = matched.slice(offset, offset + pageSize);
          return { sessions: page, total: matched.length, offset, hasMore: offset + page.length < matched.length };
        }
        case "read_instance_conversation": {
          traceRequests.push({ ...args });
          const pageSize = 4;
          const kinds = Array.isArray(args.kinds) ? args.kinds : args.kind ? [args.kind] : [];
          const events = trace.filter((event) => (!kinds.length || kinds.includes(event.kind)) && (!args.query || event.raw.includes(args.query)));
          const offset = args.offset || 0;
          return { events: events.slice(offset, offset + pageSize), total: events.length, offset, pageSize, hasMore: offset + pageSize < events.length };
        }
        case "list_instance_workspaces": return [{ id: "ws", title: "示例工作区", path: "/fixture", sessionCount: 1 }];
        default: throw new Error(`Unexpected Tauri command: ${cmd}`);
      }
    },
  };
  const assert = (ok, message) => { if (!ok) throw new Error(message); };
  const wait = async (condition, label) => {
    for (let i = 0; i < 100; i++) {
      const result = condition();
      if (result) return result;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    throw new Error(`Missing: ${label}`);
  };
  const select = (selector) => wait(() => document.querySelector(selector), selector);
  const button = (label) => wait(() => [...document.querySelectorAll("button")].find((el) => el.textContent.trim() === label && !el.disabled), label);
  const visibleText = (text) => wait(() => document.body.innerText.includes(text), text);
  const update = (el, value, event = "input") => {
    el.value = value;
    el.dispatchEvent(new Event(event, { bubbles: true }));
  };
  const noPager = (where) => {
    const pager = [...document.querySelectorAll("button")].find((el) => /上一页|下一页/.test(el.textContent));
    assert(!pager, `${where} must not render previous/next page controls`);
  };
  const observerFor = (selector) => wait(() => {
    const target = document.querySelector(selector);
    if (!target) return null;
    return [...observers].find((observer) => observer.active && observer.targets.has(target)) || null;
  }, `IntersectionObserver watching ${selector}`);
  const intersect = async (selector) => {
    if (nativeScroll) {
      (await select(selector)).scrollIntoView({ block: "center", behavior: "instant" });
      return;
    }
    const observer = await observerFor(selector);
    const target = document.querySelector(selector);
    assert(target && observer.targets.has(target), `${selector} is no longer observed`);
    observer.callback([{ isIntersecting: true, target, intersectionRatio: 1 }]);
  };
  const sessionRows = () => [...document.querySelectorAll(".sessions button")];
  const sessionTitles = () => sessionRows().map((el) => el.querySelector("strong")?.textContent.trim() ?? "");
  const eventKinds = () => [...document.querySelectorAll(".ev-row")].map((el) => el.dataset.kind);
  const row = (kind) => select(`.ev-row[data-kind=${kind}]`);
  const kindChip = (kind) => select(`.kind-filter button[data-kind="${kind}"]`);
  const kindPreset = (name) => select(`.kind-filter [data-preset="${name}"]`);
  const kindBackground = async (kind) => getComputedStyle(await row(kind)).backgroundColor;
  const rgb = (value) => {
    const match = value.match(/rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)/);
    assert(match, `Unparseable CSS color: ${value}`);
    return match.slice(1, 4).map(Number);
  };
  const luminance = (value) => {
    const [r, g, b] = rgb(value);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const dialog = () => document.querySelector("dialog.trace-dialog[open]");
  /** Shared Markdown renderer checks for the plugin document and trace preview. */
  const markdownPreview = async (scope, where) => {
    const root = await wait(() => document.querySelector(`${scope} .markdown-preview .md-body`), `${where} markdown-preview`);
    assert(root.closest(".markdown-preview"), `${where} must expose the .markdown-preview root`);
    return root;
  };
  const assertMarkdown = (root, label, { image = false } = {}) => {
    const text = root.textContent ?? "";
    assert(root.querySelector("table th") && root.querySelector("table td"), `${label} GFM table did not render`);
    assert(root.querySelector("s")?.textContent.trim(), `${label} GFM strikethrough did not render`);
    const tasks = [...root.querySelectorAll('input[type="checkbox"]')];
    assert(tasks.length >= 2 && tasks.some((box) => box.checked) && tasks.some((box) => !box.checked), `${label} GFM task list did not render`);
    assert(tasks.every((box) => box.disabled), `${label} task checkboxes must be disabled`);
    const code = root.querySelector("pre code");
    assert(code && /const (answer|trace)\s*=\s*\d+;/.test(code.textContent ?? ""), `${label} fenced code did not render`);
    assert(root.querySelector(".katex") && root.querySelector("math"), `${label} KaTeX did not render`);
    assert(root.querySelector(".katex-display") && root.querySelectorAll(".katex").length >= 2, `${label} inline and display math did not both render`);
    assert(!root.querySelector("script"), `${label} script must not become a DOM element`);
    assert(!root.querySelector("iframe, style, object, embed"), `${label} rendered unsafe raw HTML elements`);
    assert(!root.querySelector('[src*="example.invalid"]') && !root.querySelector('img:not([src^="data:image/"])'), `${label} auto-loaded a remote image`);
    const images = [...root.querySelectorAll("img")];
    if (image) {
      assert(images.length === 2 && images.every((img) => img.src.startsWith("data:image/svg+xml;base64,")), `${label} package images did not render as data URIs`);
      assert(images[0].closest(".md-image") && images[0].alt.includes("包内图标"), `${label} package image lost its .md-image wrapper or alt`);
    } else {
      assert(images.length === 0, `${label} rendered a Markdown image without a package`);
      assert(text.includes("远端轨迹图"), `${label} local-only image placeholder lost its alt text`);
    }
  };
  try {
    const card = await select(".instance-card");
    assert(!calls.includes("list_instance_plugins"), "Plugins must not load on the card list");
    assert(document.documentElement.dataset.theme === "light", "Expected a light theme baseline");
    const box = card.getBoundingClientRect();
    const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    assert(hit?.matches(".card-link"), "The card background must be clickable");
    hit.click();
    await visibleText("fixture-plugin");
    assert(document.querySelector("nav[aria-label='主功能'] [aria-current='page']")?.textContent.trim() === "实例", "Main navigation lost selection");
    (await select(".plugin-open")).click();
    const pluginDoc = await markdownPreview("dialog[open] .plugin-document", "plugin document");
    await wait(() => pluginDoc.querySelector("img[src^='data:image/svg+xml;base64,']"), "plugin package image");
    assertMarkdown(pluginDoc, "Plugin document", { image: true });
    const details = pluginDoc.querySelector("details");
    assert(details?.querySelector("summary")?.textContent === "展开说明" && !details.open, "HTML disclosure did not render closed");
    details.querySelector("summary").click();
    assert(details.open && details.querySelector("strong")?.textContent === "折叠内的 Markdown" && details.querySelector("kbd")?.textContent === "Enter", "Disclosure or mixed Markdown and HTML did not render");
    assert(pluginDoc.querySelector('p[align="center"] img[width="16"]')?.alt === "包内 HTML 图标", "HTML package image or alignment was lost");
    assert(pluginDoc.querySelector('th[align="center"]'), "Markdown table alignment was lost");
    assert(pluginDoc.textContent.includes("raw-html") && !pluginDoc.textContent.includes("plugin-xss"), "Unsafe HTML was not sanitized correctly");
    assert(!pluginDoc.querySelector("[onclick], [srcset], [ping], p[style]"), "Unsafe HTML attributes survived sanitization");
    const links = [...pluginDoc.querySelectorAll("a")];
    assert(!links.find((a) => a.textContent === "文件链接")?.hasAttribute("href"), "Local file link was retained");
    assert(links.find((a) => a.textContent === "网页链接")?.getAttribute("href") === "https://example.invalid/site", "Web link was lost");
    for (const anchor of [links.find((a) => a.textContent === "跳到说明"), pluginDoc.querySelector(".footnote-ref a[href]")]) {
      const href = anchor?.getAttribute("href");
      assert(href?.startsWith("#") && [...pluginDoc.querySelectorAll("[id]")].some((node) => node.id === href.slice(1)), "Document anchor does not match a scoped target");
    }
    assert([...pluginDoc.querySelectorAll("pre code")].some((code) => code.textContent.includes("<details>HTML 代码示例</details>")), "HTML in a code fence was interpreted");
    assert(pluginImageRequests.length === 1, `Plugin image mock was not called exactly once: ${JSON.stringify(pluginImageRequests)}`);
    assert(
      pluginImageRequests[0].id === instance.id
        && pluginImageRequests[0].name === "fixture-plugin"
        && pluginImageRequests[0].path === "assets/icon.svg",
      `Plugin image mock args were not scoped to the document: ${JSON.stringify(pluginImageRequests[0])}`,
    );
    assert(pluginDetailRequests.length === 1 && pluginDetailRequests[0].id === instance.id && pluginDetailRequests[0].name === "fixture-plugin", "Plugin detail mock args were not scoped");
    const pluginDialog = await select("dialog[open]");
    (await select("dialog[open] .ba-dialog__close")).click();
    await wait(() => !pluginDialog.open, "plugin detail dialog closed");
    assert(!pluginDialog.open, "Plugin detail dialog stayed open");
    (await button("配置文件")).click();
    const input = await select(".tree input.value");
    update(input, "新值", "change");
    window.confirm = () => false;
    (await button("工作区")).click();
    assert(!calls.includes("list_instance_workspaces"), "Changing section discarded a draft without confirmation");
    (await select(".manage .return")).click();
    await visibleText("有未保存的修改");
    (await button("保存配置")).click();
    await visibleText("已保存");
    assert(doc.text === text.replace("old # inline", '"新值" # inline'), "Visual edit altered other YAML content");
    (await button("原文")).click();
    assert((await select(".editor textarea")).value === doc.text, "Source view did not retain saved text");
    (await button("对话记录")).click();

    // Session list: first batch of two, then append the next batch from the sentinel.
    await wait(() => sessionRows().length >= 2, "first session batch");
    noPager("Session list");
    assert(JSON.stringify(sessionTitles().slice(0, 2)) === JSON.stringify(["示例会话", "第二条会话"]), "Unexpected first session batch");
    await intersect(".session-more");
    await wait(() => sessionRows().length === 3, "auto-appended session batch");
    assert(sessionRequests.at(-1).offset === 2, "Session auto-load requested the wrong offset");
    assert(JSON.stringify(sessionTitles()) === JSON.stringify(["示例会话", "第二条会话", "第三条会话"]), "Session auto-load discarded earlier rows");
    noPager("Session list after auto-load");

    // Searching resets the continuous list back to offset 0 and replaces old rows.
    update(await select(".records input[type=search]"), "关键词");
    const lightSessionInput = getComputedStyle(await select(".records input[type=search]")).backgroundColor;
    (await button("搜索")).click();
    await wait(() => sessionRequests.at(-1).query === "关键词" && sessionTitles().length === 2 && !document.body.innerText.includes("第三条会话"), "session search reset");
    const sessionSearch = sessionRequests.at(-1);
    assert(sessionSearch.offset === 0 && sessionSearch.query === "关键词", "Session search did not reset its offset");
    assert(JSON.stringify(sessionTitles()) === JSON.stringify(["示例会话", "第二条会话"]), "Search results contained stale session rows");
    noPager("Session search results");

    (await wait(() => document.querySelector('.sessions button[data-session="session-1"]'), "session row")).click();
    await wait(() => eventKinds().length >= 4, "first trace batch");
    assert(eventKinds().slice(0, 4).join(",") === "context,user,assistant,toolResult", "Unexpected first trace batch");
    assert(traceRequests[0].offset === 0 && traceRequests[0].id === instance.id && traceRequests[0].sessionId === session.id, "Initial trace request was not scoped to the session");
    noPager("Trace");
    const lightConsoleBg = getComputedStyle(await select(".console")).backgroundColor;
    await intersect(".trace-more");
    await wait(() => eventKinds().length === 5, "auto-appended trace batch");
    assert(traceRequests.at(-1).offset === 4, "Trace auto-load requested the wrong offset");
    assert(eventKinds().slice(0, 4).join(",") === "context,user,assistant,toolResult", "Trace auto-load discarded earlier rows");
    assert(eventKinds()[4] === "lifecycle", "Trace auto-load did not append the next event");
    noPager("Trace after auto-load");

    // Light theme gives each event kind its own card background.
    const lightKindBgs = {
      context: await kindBackground("context"),
      user: await kindBackground("user"),
      assistant: await kindBackground("assistant"),
      toolResult: await kindBackground("toolResult"),
    };
    assert(new Set(Object.values(lightKindBgs)).size === 4, "Light theme kind cards must have distinct computed backgrounds");

    assert((await row("context")).querySelector(".ev-kind").textContent.trim() === "上下文", "Injected user/message mislabeled");
    assert((await row("user")).querySelector(".ev-kind").textContent.trim() === "用户输入", "Human message mislabeled");
    assert((await row("toolResult")).querySelector(".ev-kind").textContent.trim() === "工具结果", "Tool result mislabeled");

    // Clicking a lane marker opens the shared BaDialog with tabs.
    const laneTrigger = await select('.lane-mark[data-kind="toolResult"]');
    laneTrigger.click();
    let openDialog = await wait(() => dialog(), "event detail dialog");
    assert(openDialog.querySelector(".ba-dialog__header h2")?.textContent.trim() === "事件详情", "Event dialog title mismatch");
    assert(openDialog.querySelector(".tab[data-tab=overview]") && openDialog.querySelector(".tab[data-tab=preview]") && openDialog.querySelector(".tab[data-tab=raw]"), "Event dialog lost its tabs");
    assert(laneTrigger.classList.contains("selected"), "Lane marker was not marked selected");
    assert((await row("toolResult")).getAttribute("aria-current") === "true", "Lane and event selection diverged");

    (await select('dialog.trace-dialog .tab[data-tab="preview"]')).click();
    const previewWrapper = await select("dialog.trace-dialog .content-pre");
    const preview = await markdownPreview("dialog.trace-dialog .content-pre", "trace preview");
    assert(previewWrapper.tagName === "DIV" && previewWrapper.querySelector(".markdown-preview"), "Trace preview lost the .content-pre wrapper around .markdown-preview");
    assertMarkdown(preview, "Trace preview");
    assert(!preview.querySelector("details, summary") && preview.textContent.includes("<summary>对话不解析 HTML</summary>"), "Raw HTML must stay literal in trace previews");
    assert(preview.textContent.includes("<script>fixture</script>"), "Trace preview did not preserve literal HTML text");
    assert(preview.textContent.includes("<script>fixture</script> 交集词"), "Trace preview lost the original event text around escaped HTML");
    assert(pluginImageRequests.length === 1, "Trace preview must not read plugin images");
    (await select('dialog.trace-dialog .tab[data-tab="raw"]')).click();
    const raw = await select("dialog.trace-dialog pre.raw-pre");
    const rawEvent = JSON.parse(raw.textContent);
    assert(rawEvent.type === "tool/result", "Raw view showed the wrong event");
    assert(rawEvent.data.content === traceMarkdown, "Raw view did not preserve the original markdown source");
    assert(raw.textContent.includes("工具标记 <script>fixture</script> 交集词"), "Raw view lost the literal original text");
    assert(raw.textContent.includes("~~旧内容~~"), "Raw view lost the original Markdown syntax");

    // Closing with the dialog button closes the modal and restores focus to the trigger.
    (await select("dialog.trace-dialog .ba-dialog__close")).click();
    await wait(() => !openDialog.open, "close button closed the dialog");
    await wait(() => document.activeElement === laneTrigger, "focus returned to the lane marker");

    // The event row is also a trigger; a native cancel event (Escape) closes and restores focus.
    const rowTrigger = await row("toolResult");
    rowTrigger.click();
    openDialog = await wait(() => dialog(), "event dialog reopened from row");
    openDialog.dispatchEvent(new Event("cancel", { cancelable: true }));
    await wait(() => !openDialog.open, "Escape/cancel closed the dialog");
    await wait(() => document.activeElement === rowTrigger, "focus returned to the event row");

    // Kind chips filter immediately through the kinds IPC array and reset the list to offset 0.
    const beforeUser = traceRequests.length;
    (await kindChip("user")).click();
    await wait(() => {
      if (traceRequests.length <= beforeUser) return false;
      const req = traceRequests.at(-1);
      return Array.isArray(req.kinds) && req.kinds.join(",") === "user" && req.offset === 0 && eventKinds().join(",") === "user";
    }, "immediate user kind filter");
    const userFiltered = traceRequests.at(-1);
    assert(userFiltered.id === instance.id && userFiltered.sessionId === session.id && userFiltered.query === "", "User kind filter was not scoped to the session");
    assert(!("kind" in userFiltered), "Array kind filters must not send the legacy single kind parameter");
    assert((await kindChip("user")).getAttribute("aria-pressed") === "true", "User kind chip was not pressed");
    assert((await kindChip("assistant")).getAttribute("aria-pressed") === "false", "Unselected kind chip was pressed");
    assert((await kindPreset("all")).getAttribute("aria-pressed") === "false", "All kinds preset stayed pressed");
    noPager("User kind filter");

    // Selecting a second kind keeps both chips pressed and returns only those two kinds.
    const beforeAssistant = traceRequests.length;
    (await kindChip("assistant")).click();
    await wait(() => {
      if (traceRequests.length <= beforeAssistant) return false;
      const req = traceRequests.at(-1);
      return Array.isArray(req.kinds) && req.kinds.join(",") === "user,assistant" && req.offset === 0 && eventKinds().join(",") === "user,assistant";
    }, "two-kind immediate filter");
    assert((await kindChip("user")).getAttribute("aria-pressed") === "true", "First selected kind chip lost its pressed state");
    assert((await kindChip("assistant")).getAttribute("aria-pressed") === "true", "Second selected kind chip was not pressed");
    assert((await kindChip("context")).getAttribute("aria-pressed") === "false", "Excluded kind chip was pressed");
    assert(document.querySelectorAll(".ev-row").length === 2, "Two-kind filter displayed unexpected rows");

    // The all preset sends an empty kinds array and restores every kind at offset 0.
    const beforeAll = traceRequests.length;
    (await kindPreset("all")).click();
    await wait(() => {
      if (traceRequests.length <= beforeAll) return false;
      const req = traceRequests.at(-1);
      return Array.isArray(req.kinds) && req.kinds.length === 0 && req.offset === 0 && eventKinds().join(",") === "context,user,assistant,toolResult";
    }, "all kinds restored");
    assert((await kindPreset("all")).getAttribute("aria-pressed") === "true", "All kinds preset was not pressed");
    assert((await kindChip("user")).getAttribute("aria-pressed") === "false" && (await kindChip("assistant")).getAttribute("aria-pressed") === "false", "Kind chips stayed pressed after restoring all kinds");

    // The conversation preset selects exactly user and assistant.
    const beforeConversation = traceRequests.length;
    (await kindPreset("conversation")).click();
    await wait(() => {
      if (traceRequests.length <= beforeConversation) return false;
      const req = traceRequests.at(-1);
      return Array.isArray(req.kinds) && req.kinds.join(",") === "user,assistant" && req.offset === 0 && eventKinds().join(",") === "user,assistant";
    }, "conversation preset");
    assert((await kindPreset("conversation")).getAttribute("aria-pressed") === "true", "Conversation preset was not pressed");
    assert((await kindPreset("all")).getAttribute("aria-pressed") === "false", "All kinds preset stayed pressed with conversation preset");
    assert((await kindChip("user")).getAttribute("aria-pressed") === "true" && (await kindChip("assistant")).getAttribute("aria-pressed") === "true", "Conversation preset did not press its kind chips");

    // The search button intersects the applied query with the active kinds and keeps offset 0.
    update(await select('.trace input[name="trace-search"]'), "交集词");
    const beforeSearch = traceRequests.length;
    (await button("搜索")).click();
    await wait(() => {
      if (traceRequests.length <= beforeSearch) return false;
      const req = traceRequests.at(-1);
      return req.query === "交集词" && Array.isArray(req.kinds) && req.kinds.join(",") === "user,assistant" && req.offset === 0 && eventKinds().join(",") === "user";
    }, "combined kind and keyword filter");
    const combined = traceRequests.at(-1);
    assert(combined.id === instance.id && combined.sessionId === session.id, "Combined filter was not scoped to the session");
    assert(document.querySelectorAll(".ev-row").length === 1, "Combined filter displayed unexpected rows");
    assert((await kindChip("user")).getAttribute("aria-pressed") === "true" && (await kindChip("assistant")).getAttribute("aria-pressed") === "true", "Submitting search discarded the active kinds");

    // DSH Default hides only lifecycle events and retains the active keyword.
    const dshPreset = await kindPreset("dsh-default");
    const beforeDefault = traceRequests.length;
    dshPreset.click();
    await wait(() => {
      if (traceRequests.length <= beforeDefault) return false;
      const req = traceRequests.at(-1);
      return req.query === "交集词" && req.kinds?.join(",") === "user,context,system,assistant,toolCall,toolResult" && req.offset === 0 && eventKinds().join(",") === "user,toolResult";
    }, "DSH default preset with keyword applied");
    assert(dshPreset.textContent.trim() === "DSH 默认" && dshPreset.getAttribute("aria-pressed") === "true", "DSH default preset was not pressed");
    const chips = [...document.querySelectorAll(".kind-filter .kind-chip")];
    assert(chips.length === 7 && chips.every((chip) => chip.getAttribute("aria-pressed") === String(chip.dataset.kind !== "lifecycle")), "DSH default did not select every non-lifecycle chip");
    const lifecycleChip = await kindChip("lifecycle");
    lifecycleChip.click();
    await wait(() => dshPreset.getAttribute("aria-pressed") === "false" && eventKinds().join(",") === "user,toolResult,lifecycle", "lifecycle chip overrides DSH default");
    lifecycleChip.click();
    await wait(() => dshPreset.getAttribute("aria-pressed") === "true" && eventKinds().join(",") === "user,toolResult", "manual selection matches DSH default again");

    // Restoring all kinds with the keyword still applied brings excluded matching kinds back.
    const beforeAllWithQuery = traceRequests.length;
    (await kindPreset("all")).click();
    await wait(() => {
      if (traceRequests.length <= beforeAllWithQuery) return false;
      const req = traceRequests.at(-1);
      return req.query === "交集词" && Array.isArray(req.kinds) && req.kinds.length === 0 && req.offset === 0 && eventKinds().join(",") === "user,toolResult,lifecycle";
    }, "all kinds with keyword applied");

    // Clearing the keyword restores the complete first trace page from offset 0.
    const beforeClear = traceRequests.length;
    (await button("清除")).click();
    await wait(() => {
      if (traceRequests.length <= beforeClear) return false;
      const req = traceRequests.at(-1);
      return req.query === "" && Array.isArray(req.kinds) && req.kinds.length === 0 && req.offset === 0 && eventKinds().join(",") === "context,user,assistant,toolResult";
    }, "trace filters cleared");
    assert((await kindPreset("all")).getAttribute("aria-pressed") === "true", "Clearing filters did not restore the all kinds preset");

    (await button("工作区")).click();
    await visibleText("示例工作区");
    await visibleText("1 个会话");
    (await select(".manage .return")).click();
    await select(".instance-card");

    // Theme is driven by html[data-theme]; dark mode changes the reading surfaces.
    (await button("设置")).click();
    (await select('input[name="dshl-theme"][value="dark"]')).click();
    await wait(() => document.documentElement.dataset.theme === "dark", "dark theme attribute");
    assert(document.documentElement.matches(':root[data-theme="dark"]'), "Theme did not project onto html[data-theme]");
    assert(localStorage.getItem("dshl.theme") === "dark", "Theme choice was not persisted");

    (await button("实例")).click();
    await visibleText("测试实例");
    (await select(".instance-card .card-link")).click();
    await visibleText("fixture-plugin");
    (await button("对话记录")).click();
    await wait(() => document.querySelectorAll(".sessions button").length >= 2, "session list in dark theme");
    const darkSessionInput = getComputedStyle(await select(".records input[type=search]")).backgroundColor;
    assert(darkSessionInput !== lightSessionInput && luminance(darkSessionInput) < luminance(lightSessionInput), "Dark theme did not change the session search surface");
    const darkSessionText = getComputedStyle(await select(".sessions button")).color;
    assert(luminance(darkSessionText) > 150, `Dark session row text is not readable: ${darkSessionText}`);

    (await wait(() => document.querySelector('.sessions button[data-session="session-1"]'), "session row in dark theme")).click();
    await wait(() => eventKinds().length >= 4, "trace loaded in dark theme");
    const darkConsoleBg = getComputedStyle(await select(".console")).backgroundColor;
    assert(darkConsoleBg !== lightConsoleBg && luminance(darkConsoleBg) < luminance(lightConsoleBg), "Dark theme did not change the trace reading surface");
    assert(luminance(await getComputedStyle(await select(".ev-row")).color) > 150, "Dark trace row text is not readable");

    // Dark theme changes the same kind's color and keeps different kinds distinct.
    const darkKindBgs = {
      context: await kindBackground("context"),
      user: await kindBackground("user"),
      assistant: await kindBackground("assistant"),
      toolResult: await kindBackground("toolResult"),
    };
    assert(new Set(Object.values(darkKindBgs)).size === 4, "Dark theme kind cards must have distinct computed backgrounds");
    for (const kind of Object.keys(lightKindBgs)) {
      assert(darkKindBgs[kind] !== lightKindBgs[kind], `Dark theme did not change the ${kind} card color`);
      assert(luminance(darkKindBgs[kind]) < luminance(lightKindBgs[kind]), `Dark theme ${kind} card is not darker: ${darkKindBgs[kind]} vs ${lightKindBgs[kind]}`);
    }

    const darkRowTrigger = await row("toolResult");
    darkRowTrigger.click();
    const darkDialog = await wait(() => dialog(), "dark event dialog");
    (await select('dialog.trace-dialog .tab[data-tab="preview"]')).click();
    await markdownPreview("dialog.trace-dialog .content-pre", "dark trace preview");
    const darkDialogBg = getComputedStyle(darkDialog).backgroundColor;
    assert(luminance(darkDialogBg) < 80, `Event dialog is not dark: ${darkDialogBg}`);
    const darkPre = await select("dialog.trace-dialog .content-pre");
    const darkPreBg = getComputedStyle(darkPre).backgroundColor;
    const darkPreColor = getComputedStyle(darkPre).color;
    assert(luminance(darkPreBg) < 80, `Preview surface is not dark: ${darkPreBg}`);
    assert(luminance(darkPreColor) > 150, `Preview text is not readable on dark: ${darkPreColor}`);
    assert(darkPre.textContent.includes("<script>fixture</script>"), "Dark preview lost literal text");
    const darkMarkdown = await select("dialog.trace-dialog .content-pre .markdown-preview .md-body");
    assert(darkMarkdown.querySelector("table") && darkMarkdown.querySelector(".katex") && darkMarkdown.querySelector("s"), "Dark preview lost Markdown rendering");

    document.body.dataset.smoke = "passed";
  } catch (error) {
    document.body.dataset.smoke = "failed";
    document.body.dataset.smokeError = String(error);
  } finally {
    if (nativeScroll) {
      await fetch("/smoke-result", { method: "POST", body: document.body.dataset.smokeError || "passed" });
    }
  }
}

const nativeScroll = process.env.SMOKE_NATIVE_SCROLL === "1";
const nativeResult = Promise.withResolvers();
const server = createServer(async (req, res) => {
  try {
    const path = new URL(req.url, "http://127.0.0.1").pathname;
    if (nativeScroll && path === "/smoke-result" && req.method === "POST") {
      let result = "";
      for await (const chunk of req) result += chunk;
      res.writeHead(204).end();
      nativeResult.resolve(result);
      return;
    }
    if (path !== "/" && !/^\/assets\/[\w.%-]+$/.test(path)) { res.writeHead(404).end(); return; }
    const file = path === "/" ? "/index.html" : path;
    let body = await readFile(new URL(`../dist${file}`, import.meta.url));
    if (path === "/") body = body.toString().replace("</body>", () => `<script>(${fixture.toString().replaceAll("</script", "<\\/script")})(${nativeScroll});</script></body>`);
    const mime = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".png": "image/png" };
    res.writeHead(200, { "Content-Type": mime[extname(file)] ?? "application/octet-stream" }).end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
try {
  await using profile = await mkdtempDisposable(fileURLToPath(new URL("../.smoke-chrome-", import.meta.url)));
  const size = nativeScroll ? "600,600" : "1100,800";
  // Native IntersectionObserver needs real rendering frames, which --dump-dom's
  // virtual-time budget can skip entirely. Report over the fixture server instead.
  const captureFlags = nativeScroll ? [] : ["--virtual-time-budget=30000", "--dump-dom"];
  const child = spawn(process.env.CHROMIUM || "chromium", ["--headless", "--disable-gpu", "--disable-dev-shm-usage", ...captureFlags, `--user-data-dir=${profile.path}`, `--window-size=${size}`, `http://127.0.0.1:${server.address().port}`]);
  let output = "";
  let diagnostics = "";
  child.stdout.setEncoding("utf8").on("data", (s) => output += s);
  child.stderr.setEncoding("utf8").on("data", (s) => diagnostics += s);
  const exit = new Promise((resolve, reject) => { child.on("error", reject); child.on("close", resolve); });
  if (nativeScroll) {
    let timeout;
    try {
      const result = await Promise.race([
        nativeResult.promise,
        exit.then((code) => `Chromium exited early (${code})\n${diagnostics}`),
        new Promise((resolve) => { timeout = setTimeout(() => resolve(`Native smoke test timed out\n${diagnostics}`), 30000); }),
      ]);
      if (result !== "passed") throw new Error(result);
    } finally {
      clearTimeout(timeout);
      child.kill();
      await exit.catch(() => {});
    }
  } else {
    const code = await exit;
    if (code !== 0 || !output.includes('data-smoke="passed"')) {
      throw new Error(output.match(/data-smoke-error="([^"]+)"/)?.[1] || `Chromium did not finish smoke test (exit ${code})\n${diagnostics}`);
    }
  }
  console.log(`Instance management smoke test passed (mock IPC, ${nativeScroll ? "native" : "mock"} IntersectionObserver)`);
} finally {
  server.close();
}
