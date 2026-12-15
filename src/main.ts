import { createApp } from "vue";
import App from "./App.vue";
import "./assets/main.css";
import { initTheme } from "./libs/theme";
import { createMemoryHistory, createRouter } from "vue-router";

import Instances from "./pages/Instances.vue";
import VersionsPage from "./pages/VersionsPage.vue";
import SharedPage from "./pages/SharedPage.vue";
import SettingsPage from "./pages/SettingsPage.vue";
import LogsPage from "./pages/LogsPage.vue";
import ModelsPage from "./pages/ModelsPage.vue";

const router = createRouter({
  // 桌面应用没有真实 URL，用内存路由
  history: createMemoryHistory(),
  routes: [
    { path: "/", redirect: "/instances" },
    { path: "/instances", name: "instances", component: Instances },
    { path: "/instances/:id", name: "instance-manage", component: () => import("./pages/InstanceManagePage.vue") },
    { path: "/versions", name: "versions", component: VersionsPage },
    { path: "/shared", name: "shared", component: SharedPage },
    { path: "/settings", name: "settings", component: SettingsPage },
    { path: "/models", name: "models", component: ModelsPage },
    { path: "/logs", name: "logs", component: LogsPage },
  ],
});

// 外观在挂载前定下来：首屏脚本已写过一次，这里同步系统变化监听
initTheme();

createApp(App).use(router).mount("#app");

/*
 * 鼠标点击光效：技能默认接入未修改的 ba-click-fx 引擎。
 * 它自己按 prefers-reduced-motion 判断是否绘制，无需在这里再判断。
 */
void import("./assets/ba/ba-effects-upstream.js").then((module) => {
  module.install({ root: document });
});
