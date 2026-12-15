<script lang="ts" setup>
/**
 * 应用外壳：顶栏（唯一的程序主标题标志）+ 左侧主功能菜单栏 + 正文 + 右侧灵动岛。
 *
 * 视觉依据 ba-frontend-style：白底顶栏带左侧渐淡三角拼片、浅蓝侧栏配白色选中项、
 * 几何呼吸背景。主标题标志全程序只此一份，子页面不再重复。
 *
 * 主功能导航用左侧竖排：桌面窗口宽高比下竖排比横排更好读，
 * 一屏放得下全部六项，不必在横向空间里挤。
 */
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { RouterView, useRoute, useRouter } from "vue-router";
import BaIcon from "./components/BaIcon.vue";
import IslandHost from "./components/IslandHost.vue";
import { useRunningStore } from "./libs/running";
import { isDark } from "./libs/theme";
import brandLogoLight from "./assets/ba/app-title.png";
import brandLogoDark from "./assets/ba/app-title-dark.png";

const router = useRouter();
const route = useRoute();

const { initSessionEvents, disposeSessionEvents } = useRunningStore();
/**
 * 主标题标志：同一几何与分段（Hello 蓝 / DSH 深色，交界处即光环斜杠），
 * 深色模式只把深色段换成浅蓝，保证在深底上仍然可读——始终只显示一个实例。
 */
const brandLogo = computed(() => (isDark.value ? brandLogoDark : brandLogoLight));
/** 事件监听是否就绪。失败时显示在界面顶部，否则实例会一直卡在「正在拉起」而无从排查。 */
const eventsReady = ref(false);
const eventsError = ref<string | null>(null);

/** 侧栏当前选中项与路由同步。 */
const activeNav = computed(() => route.name === "instance-manage" ? "instances" : route.name);

const navItems = [
  { value: "instances", label: "实例", icon: "instance" },
  { value: "versions", label: "版本", icon: "version" },
  { value: "models", label: "模型", icon: "model" },
  { value: "shared", label: "共享", icon: "shared" },
  { value: "logs", label: "日志", icon: "log" },
  { value: "settings", label: "设置", icon: "settings" },
];

function navigate(path: string) {
  if (route.path !== `/${path}`) router.push(`/${path}`);
}

onMounted(async () => {
  try {
    await initSessionEvents();
    eventsReady.value = true;
    eventsError.value = null;
  } catch (cause) {
    eventsError.value = cause instanceof Error ? cause.message : String(cause);
    console.error("注册会话事件监听失败:", cause);
  }
});

onBeforeUnmount(async () => {
  await disposeSessionEvents();
});
</script>

<template>
  <div class="dshl-shell ba-theme">
    <!-- 顶栏：唯一的主标题标志放在这里 -->
    <header class="ba-topbar dshl-topbar">
      <div class="topbar-brand">
        <img class="brand-logo" :src="brandLogo" alt="Hello DSH 实例启动器" />
        <span class="brand-sub">多版本 · 隔离实例</span>
      </div>
      <div class="topbar-meta">
        <span class="meta-chip">v0.1.0</span>
      </div>
    </header>

    <p v-if="eventsError" class="dshl-note is-warn events-banner" role="alert">
      会话事件监听失败，实例状态将无法更新：{{ eventsError }}
    </p>

    <!-- 主体：左侧主功能菜单栏 + 正文 -->
    <div class="dshl-body">
      <nav class="dshl-sidenav" aria-label="主功能">
        <button
          v-for="item in navItems"
          :key="item.value"
          type="button"
          class="sidenav-item"
          :aria-current="activeNav === item.value ? 'page' : undefined"
          @click="navigate(item.value)"
        >
          <BaIcon class="sidenav-icon" :name="item.icon" :size="22" />
          <span class="sidenav-label">{{ item.label }}</span>
        </button>

        <!-- 底栏末端的小装饰槽：只有一个区域放，不用铺满 -->
        <svg class="sidenav-motifs" aria-hidden="true" viewBox="0 0 72 16">
          <path d="M4 8 10 2l6 6-6 6zM20 8l6-6 6 6-6 6zM36 8l6-6 6 6-6 6zM52 8l6-6 6 6-6 6z" fill="currentColor"/>
        </svg>
      </nav>

      <div class="dshl-main">
        <RouterView :key="route.path" />
      </div>
    </div>

    <!-- 右侧灵动岛 -->
    <IslandHost />
  </div>
</template>

<style scoped>
.dshl-topbar {
  position: relative;
  z-index: 3;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
  padding: 12px clamp(16px, 3vw, 34px);
  background: var(--dshl-topbar);
  box-shadow: 0 3px 8px var(--dshl-shadow-weak);
}

/* 顶栏左侧沿用 Common_Top_Menu_Bg 的渐淡三角拼片 */
.dshl-topbar::before {
  content: "";
  position: absolute;
  inset: 0 auto 0 0;
  width: min(360px, 60%);
  z-index: -1;
  pointer-events: none;
  background: url("./assets/ba/sprites/Common_Top_Menu_Bg.png") left top / auto 180% no-repeat;
  mask-image: linear-gradient(90deg, #000 35%, transparent);
  -webkit-mask-image: linear-gradient(90deg, #000 35%, transparent);
  opacity: 0.72;
}

.topbar-brand {
  display: flex;
  align-items: center;
  gap: 16px;
  min-width: 0;
}

/* 品牌标志：全程序唯一，保留完整光环与交叉图形 */
.brand-logo {
  height: 46px;
  width: auto;
  max-width: 320px;
  object-fit: contain;
  object-position: left center;
}

.brand-sub {
  padding-left: 16px;
  border-left: 1px solid var(--dshl-line);
  font-size: 0.8rem;
  font-weight: 700;
  color: var(--dshl-text-muted);
  white-space: nowrap;
}

.topbar-meta {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
}

.meta-chip {
  padding: 3px 10px;
  border-radius: 999px;
  background: var(--dshl-tag-bg);
  border: 1px solid var(--dshl-tag-border);
  color: var(--dshl-tag-text);
  font-size: 0.74rem;
  font-weight: 700;
}

/* 主体：侧栏 + 正文 */
.dshl-body {
  position: relative;
  z-index: 1;
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: stretch;
}

/*
 * 左侧主功能菜单栏：浅蓝底、白色选中项，参照 BA 分类设置侧栏的层次。
 * 选中项用白底 + 左侧青边，不是靠颜色猜。
 */
.dshl-sidenav {
  position: relative;
  flex: none;
  width: 168px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 14px 10px 16px;
  background: var(--dshl-sidenav);
  border-right: 1px solid var(--dshl-sidenav-border);
  overflow-y: auto;
}

.sidenav-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 11px;
  min-height: 46px;
  padding: 8px 12px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--dshl-nav-text);
  font-size: 0.9rem;
  font-weight: 800;
  text-align: left;
  cursor: pointer;
  transition:
    background-color 160ms ease,
    color 160ms ease;
}

.sidenav-item:hover {
  background: var(--dshl-sidenav-hover);
}

.sidenav-item[aria-current="page"] {
  background: var(--dshl-sidenav-active);
  color: var(--dshl-nav-active-text);
  box-shadow: 0 2px 5px var(--dshl-shadow-weak);
}

/* 选中项左侧的青色细边 */
.sidenav-item[aria-current="page"]::before {
  content: "";
  position: absolute;
  left: 0;
  top: 9px;
  bottom: 9px;
  width: 4px;
  border-radius: 2px;
  background: var(--dshl-cyan);
}

.sidenav-icon {
  flex: none;
  opacity: 0.9;
}

.sidenav-item[aria-current="page"] .sidenav-icon {
  opacity: 1;
  filter: drop-shadow(0 0 5px #72daff66);
}

.sidenav-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 侧栏底部的四个小图案：只此一处，低对比度 */
.sidenav-motifs {
  position: absolute;
  left: 14px;
  bottom: 16px;
  width: 72px;
  height: 16px;
  color: var(--dshl-motif);
  opacity: 0.6;
  pointer-events: none;
}

.events-banner {
  position: fixed;
  top: 12px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 3000;
  max-width: 80vw;
  box-shadow: 0 6px 18px var(--dshl-shadow-strong);
}

/* 窄屏：侧栏收成图标条，标签留给读屏 */
@media (max-width: 760px) {
  .dshl-sidenav {
    width: 58px;
    padding-inline: 6px;
  }

  .sidenav-item {
    justify-content: center;
    padding-inline: 0;
  }

  .sidenav-label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }

  .sidenav-motifs {
    display: none;
  }

  .brand-sub {
    display: none;
  }

  .brand-logo {
    height: 34px;
  }
}
</style>
