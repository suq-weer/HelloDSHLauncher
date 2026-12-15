<script lang="ts" setup>
/**
 * 共享配置页：账号登录态与模型提供商。
 *
 * 要把「共享 vs 可编辑」的代价写清楚：模型提供商走共享 overlay，
 * 因此实例内 Web 界面的模型设置页会拒绝保存，模型统一在这里改。
 */
import { onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import { errorMessage, getSharedView } from "../libs/ipc";
import type { SharedView } from "../types";

const view = ref<SharedView | null>(null);
const providersYaml = ref("");
const loading = ref(true);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);

async function refresh() {
  loading.value = true;
  error.value = null;
  try {
    const data = await getSharedView();
    view.value = data;
    providersYaml.value = data.providersYaml;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

onMounted(refresh);
</script>

<template>
  <div class="dshl-page">
    <header class="dshl-page-head">
      <div>
        <h2>共享配置</h2>
        <p class="dshl-page-desc">
          这里的东西跨实例共享；实例自己的会话、插件与存储不在这里。
        </p>
      </div>
      <BaButton
        variant="white"
        icon-only
        icon="refresh"
        aria-label="刷新"
        title="刷新"
        :disabled="loading"
        @click="refresh"
      />
    </header>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>
    <p v-if="notice" class="dshl-note">{{ notice }}</p>

    <!-- 账号登录态 -->
    <section>
      <h3 class="dshl-section-title">账号登录态</h3>
      <div class="dshl-panel form-panel">
        <div class="block-row">
          <span class="state-dot" :class="view?.loggedIn ? 'is-ok' : 'is-none'"></span>
          <div>
            <p class="block-title">
              {{ view?.loggedIn ? "已共享登录态" : "尚未登录" }}
            </p>
            <p class="block-desc">
              <template v-if="view?.loggedIn">
                任一实例完成登录后，启动器会把账号条目写回共享文件，其他实例下次启动自动带上。
              </template>
              <template v-else>
                先在任一实例里登录一次，停止该实例后账号会写到这里；之后新建的实例自动继承。
              </template>
            </p>
          </div>
        </div>
        <p v-if="view" class="block-path dshl-mono">{{ view.credentialsPath }}</p>
        <p class="dshl-note">
          共享的只有 <span class="dshl-mono">deepseek-account-platform/*</span> 账号条目。
          每个实例自己的浏览器会话密钥仍留在各实例目录里，不会互相串。
        </p>
      </div>
    </section>

    <!-- 模型提供商 -->
    <section>
      <h3 class="dshl-section-title">模型提供商</h3>
      <div class="dshl-panel form-panel">
        <p class="block-desc">
          这里写的是 dsh 里 <span class="dshl-mono">llm-pi-ai</span> 插件行的
          <span class="dshl-mono">providers</span> 配置。所有未单独设置「使用自己的模型提供商」的实例都会读到它。
        </p>
        <p class="dshl-note is-warn">
          因为这是启动器追加的 overlay，它压在各实例之上，所以实例内 Web 界面的「模型设置」页会拒绝保存（提示被更高层覆盖）。
          模型统一在「模型」页用结构化表单改，下面这段只读。
        </p>

        <span class="dshl-label">providers（YAML，只读）</span>
        <!-- 只用来核对最终写进 patch 的内容；编辑走「模型」页的结构化表单。 -->
        <pre v-if="providersYaml.trim()" class="yaml-readonly dshl-mono">{{ providersYaml }}</pre>
        <p v-else class="block-desc yaml-empty">
          还没有配置任何提供商。去「模型」页添加，这里会显示生成的 YAML。
        </p>

        <p v-if="view" class="block-path dshl-mono">{{ view.providersPath }}</p>

        <div class="block-actions">
          <BaButton variant="ghost" angle="0" size="sm" @click="$router.push('/models')">
            去模型页编辑
          </BaButton>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.form-panel {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.block-row {
  display: flex;
  align-items: flex-start;
  gap: 11px;
}

.block-title {
  margin: 0;
  font-size: 0.96rem;
  font-weight: 800;
  color: var(--dshl-text);
}

.block-desc {
  margin: 0;
  font-size: 0.84rem;
  line-height: 1.6;
  color: var(--dshl-text-muted);
}

.block-path {
  margin: 0;
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
}

.state-dot {
  width: 11px;
  height: 11px;
  border-radius: 50%;
  margin-top: 5px;
  flex: none;
}

.state-dot.is-ok {
  background: #1f9d84;
  box-shadow: 0 0 0 3px #1f9d842e;
}

.state-dot.is-none {
  background: var(--dshl-text-faint);
}

.yaml-readonly {
  margin: 0;
  padding: 12px 14px;
  border-radius: 8px;
  background: var(--dshl-surface-soft);
  border: 1px solid var(--dshl-line-soft);
  font-size: 0.78rem;
  line-height: 1.6;
  max-height: 320px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.yaml-empty {
  padding: 14px;
  border-radius: 8px;
  background: var(--dshl-surface-soft);
  border: 1px dashed var(--dshl-line-strong);
}

.block-actions {
  display: flex;
  justify-content: flex-end;
}
</style>
