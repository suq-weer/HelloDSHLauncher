# 外观系统（浅色 / 深色）与主标题标志

## 结论
深色模式沿用同一套 BA 视觉语言，只换承载面与文字层级；按钮的四种亮面填充
（青蓝 / 浅蓝 / 白 / 黄）保持不变。顶栏唯一主标题标志由 `DSH/实例启动器` 改为 `Hello/DSH`，
`/` 处即蓝色 `Hello` 与深色 `DSH` 的颜色交界（光环与交叉图形所在）。

## 入口
- `src/assets/theme.css`：`--dshl-*` 语义令牌（浅色在 `:root`，深色在 `html[data-theme="dark"]`），
  以及 BA 共享组件（顶栏、弹窗、输入框、禁用/无框按钮、背景呼吸）的深色承接。
- `src/assets/main.css`：全局视觉层，颜色全部引用令牌，不再写死十六进制。
- `src/libs/theme.ts`：`auto / light / dark` 三态，存 `localStorage["dshl.theme"]`，监听系统外观。
- `index.html`：首屏内联脚本预置 `data-theme`，避免先白后黑闪一下。
- `src/pages/SettingsPage.vue`：「外观」三选一，选择立即生效并记住。
- `src/assets/ba/app-title.png` / `app-title-dark.png`：同一几何的两套导出；深色模式只换
  深色段（含光环）为浅蓝，保证深底上可读。任何时刻只渲染一个 `<img>`。

## 令牌分工
| 令牌组 | 用途 |
| --- | --- |
| `--dshl-bg / topbar / sidenav* / surface*` | 页面、顶栏、侧栏、卡片、输入、槽位 |
| `--dshl-text / text-soft / text-muted / text-faint` | 四级文字 |
| `--dshl-line* / navy / cyan / accent / focus` | 结构线、标题块、强调、焦点环 |
| `--dshl-note* / danger* / ok* / launch*` | 提示条与状态标签（只用于文字、描边、角标） |
| `--dshl-shadow-* / scrim` | 阴影与遮罩；深色下换纯黑，否则深蓝投影在深底上等于不存在 |

## 深色取值要点
- 页底 `#0d1b2b`，承载面 `#17293d`，输入面 `#102032`；背景贴图用 `multiply` 压成夜色。
- 深色文字 `#e4eff8`；弱字 `#93a9bd`。
- 亮面按钮文字固定藏青 `#22405e`，无框/描边按钮反过来用浅蓝 `#cfe6f7`。
- 关键对比度：正文 12.7:1，弱字 6.1:1，主按钮字 6.7:1，提示条 10.8:1，错误条 8.4:1。

## 验收记录（2026-12-12）
- `vue-tsc --noEmit && vite build` 通过。
- 生产产物（`dist/`）在浏览器中以 Tauri IPC 桩渲染：浅/深两套的顶栏、侧栏、实例卡、
  表单、弹窗、日志、模型页、窄屏（720 宽）均检查；`pnpm tauri dev` 未启动（Rust 未改）。
- 深色下修复过一处问题：亮面按钮继承了浅色文字，白底图标按钮变成白块；现按填充反色。
