/**
 * 外观模式：跟随系统 / 浅色 / 深色。
 *
 * 深色模式是 BA 视觉层的第二套取值（见 assets/theme.css），不改业务。
 * 选择存在 localStorage：Tauri 的 WebView 数据目录会保留，重启后仍生效；
 * 首屏由 index.html 里的内联脚本预置 data-theme，避免先白后黑闪一下。
 */
import { computed, ref } from "vue";

export type ThemeMode = "auto" | "light" | "dark";

const STORAGE_KEY = "dshl.theme";
const systemQuery =
  typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;

function readMode(): ThemeMode {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored === "light" || stored === "dark" || stored === "auto") return stored;
  } catch {
    // 隐私模式或存储被禁用时退回跟随系统
  }
  return "auto";
}

/** 用户选择，auto 表示跟随系统。 */
export const themeMode = ref<ThemeMode>(readMode());
const systemDark = ref(systemQuery?.matches ?? false);

/** 当前实际生效的是不是深色。 */
export const isDark = computed(
  () => themeMode.value === "dark" || (themeMode.value === "auto" && systemDark.value),
);

function paint() {
  const root = document.documentElement;
  const dark = isDark.value;
  root.dataset.theme = dark ? "dark" : "light";
  // 让原生滚动条、select、日期选择器跟着换色
  root.style.colorScheme = dark ? "dark" : "light";
}

/** 切换外观，写入存储并立即生效。 */
export function setThemeMode(mode: ThemeMode) {
  themeMode.value = mode;
  try {
    localStorage.setItem(STORAGE_KEY, mode);
  } catch {
    // 存不住就只在本次会话生效，不影响渲染
  }
  paint();
}

/** 启动时调用一次：同步首屏状态，并监听系统外观变化。 */
export function initTheme() {
  systemQuery?.addEventListener("change", (event) => {
    systemDark.value = event.matches;
    paint();
  });
  paint();
}
