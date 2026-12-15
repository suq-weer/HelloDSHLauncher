<script lang="ts" setup>
/**
 * 模型配置页：复刻 dsh 原版「设置 → 模型」的信息架构。
 *
 * 原版由三个来源聚合（配置目录 / settings / 凭据），启动器只有一个共享
 * providers 文件，所以把三者摊平成「一个提供商一张卡片」。交互沿用原版：
 *
 * - 纵向列表，一行一个提供商；点「编辑」就地展开成编辑卡，不再弹窗；
 * - 状态用圆点 + 文字：已配置（绿）/ 未配置密钥（红 + 文字）/ 其余不显示点；
 * - 底部整行虚线「+ 添加模型提供商」，展开成添加卡。
 *
 * 密钥存在共享凭据文件里（refs），providers 里只用 apiKeyEnv 引用它。
 * 因为 providers 走共享 overlay，实例内 Web 的模型页会被只读，改动统一在这里做。
 */
import { computed, onMounted, ref } from "vue";
import BaButton from "../components/BaButton.vue";
import BaDialog from "../components/BaDialog.vue";
import BaIcon from "../components/BaIcon.vue";
import {
  deleteProvider,
  discoverProviderModels,
  errorMessage,
  listProviders,
  saveProvider,
} from "../libs/ipc";
import type { ProviderEntry, ProviderModel, ProviderView } from "../types";

/** 可选的接口协议，与 dsh 的 pi-ai 适配器一致。 */
const PROTOCOLS = [
  { value: "openai-completions", label: "OpenAI Chat Completions" },
  { value: "openai-responses", label: "OpenAI Responses" },
  { value: "anthropic-messages", label: "Anthropic Messages" },
  { value: "google-generative-ai", label: "Google Generative AI" },
];

const entries = ref<ProviderView[]>([]);
const loading = ref(true);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);

/** 正在编辑的 provider 名；null 表示没有展开任何卡片。 */
const editing = ref<string | null>(null);
/** 是否处于「添加」状态。 */
const adding = ref(false);

/** 编辑中的草稿。独立于列表，取消时直接丢弃。 */
interface Draft {
  provider: string;
  displayName: string;
  baseURL: string;
  api: string;
  apiKeyEnv: string;
  apiKey: string;
  models: ProviderModel[];
  /** 高级设置是否展开。 */
  advanced: boolean;
  /** 本次是否改过密钥（没改就保留原值）。 */
  keyTouched: boolean;
}

const draft = ref<Draft | null>(null);
const saving = ref(false);

/** 保存前的默认值警告对话框。 */
const warnDialogOpen = ref(false);
/** 待确认的保存动作。 */
let pendingSave: (() => Promise<void>) | null = null;
/** 哪些模型会用到默认容量。 */
const defaultCapacityModels = ref<string[]>([]);

/** 正在探测模型的提供商（用 route 名区分，编辑卡与添加卡共用）。 */
const discovering = ref(false);
/** 探测结果提示。 */
const discoveryNote = ref<string | null>(null);

function emptyDraft(): Draft {
  return {
    provider: "",
    displayName: "",
    baseURL: "",
    api: PROTOCOLS[0].value,
    apiKeyEnv: "",
    apiKey: "",
    models: [],
    advanced: false,
    keyTouched: false,
  };
}

async function refresh() {
  loading.value = true;
  error.value = null;
  try {
    const view = await listProviders();
    entries.value = view.entries;
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    loading.value = false;
  }
}

/** 从已有条目开始编辑。 */
function startEdit(entry: ProviderView) {
  adding.value = false;
  editing.value = entry.provider;
  draft.value = {
    provider: entry.provider,
    displayName: entry.displayName ?? "",
    baseURL: entry.baseURL ?? "",
    api: entry.api ?? PROTOCOLS[0].value,
    apiKeyEnv: entry.apiKeyEnv ?? "",
    apiKey: "",
    models: (entry.models ?? []).map((model) => ({ ...model })),
    advanced: false,
    keyTouched: false,
  };
}

/** 打开添加卡。 */
function startAdd() {
  editing.value = null;
  adding.value = true;
  draft.value = emptyDraft();
}

function cancel() {
  editing.value = null;
  adding.value = false;
  draft.value = null;
}

/** 编辑里的 route 名是否与别的条目冲突（新增时）。 */
const routeTaken = computed(() => {
  if (!adding.value || !draft.value) return false;
  const name = draft.value.provider.trim();
  return name.length > 0 && entries.value.some((entry) => entry.provider === name);
});

/**
 * 这个 route 是否缺 Base URL。
 *
 * dsh 的 pi-ai 只对内置目录里已知的路由提供默认端点；自定义 route
 * （名字不在内置目录里）必须自己声明 baseURL，否则 dsh 报
 * “model "xxx" needs a baseURL; the installed catalog does not describe this route”。
 *
 * 启动器里的 provider 都是用户自己声明的，所以一律需要地址。
 */
const baseURLMissing = computed(() => {
  const current = draft.value;
  if (!current) return false;
  return !/^https?:\/\//i.test(current.baseURL.trim());
});

/** Base URL 填了但不是合法 http(s) 地址。 */
const baseURLInvalid = computed(() => {
  const current = draft.value;
  if (!current) return false;
  const url = current.baseURL.trim();
  return url.length > 0 && !/^https?:\/\//i.test(url);
});

/** 草稿是否可保存。原版对自定义创建要求较严。 */
const canSave = computed(() => {
  const current = draft.value;
  if (!current || saving.value) return false;
  const route = current.provider.trim();
  if (!route) return false;
  if (!/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/.test(route)) return false;
  if (routeTaken.value) return false;
  // 新增时要求 baseURL 与至少一个模型，和原版自定义创建一致。
  if (adding.value) {
    if (!/^https?:\/\//i.test(current.baseURL.trim())) return false;
    if (current.models.every((model) => !model.id.trim())) return false;
  }
  // 编辑已有 provider 时同样要求地址：dsh 只给内置目录里的路由默认端点，
  // 自定义 route 缺 baseURL 会被 dsh 拒绝加载，保存了也白保存。
  if (baseURLMissing.value) return false;
  return true;
});

/**
 * 保存入口：先检查有没有模型会落到默认容量。
 *
 * 留空不等于没设置——dsh 会退到 DEFAULT_CONTEXT_WINDOW(1M) / DEFAULT_MAX_TOKENS(128K)。
 * 这层提示是为了让用户明确知道自己在用默认值，而不是以为漏填了。
 */
async function save() {
  const current = draft.value;
  if (!current || !canSave.value) return;

  const usingDefaults = current.models
    .filter((model) => model.id.trim())
    .filter((model) => !kindLabel(model))
    .filter((model) => !model.contextWindow || !model.maxTokens)
    .map((model) => model.id.trim());

  if (usingDefaults.length > 0) {
    defaultCapacityModels.value = usingDefaults;
    warnDialogOpen.value = true;
    pendingSave = doSave;
    return;
  }
  await doSave();
}

/** 真正落盘。 */
async function doSave() {
  const current = draft.value;
  if (!current || !canSave.value) return;
  saving.value = true;
  error.value = null;
  notice.value = null;
  try {
    const route = current.provider.trim();
    // 引用名留空时按 route 派生：my-provider → MY_PROVIDER_API_KEY。
    // 与 dsh 原版的 derivedKeyRef 同义，保证密钥有地方存。
    const explicit = current.apiKeyEnv.trim();
    const reference = explicit || (current.apiKey.trim() ? deriveKeyRef(route) : undefined);

    const entry: ProviderEntry = {
      provider: route,
      displayName: current.displayName.trim() || undefined,
      baseURL: current.baseURL.trim() || undefined,
      api: current.api || undefined,
      apiKeyEnv: reference,
      models: current.models.filter((model) => model.id.trim()),
    };
    // 只有用户真的动过密钥才写，否则空值会覆盖已存的密钥。
    const key = current.keyTouched ? current.apiKey : undefined;
    await saveProvider(entry, key);
    notice.value = `${entry.provider} 已保存，下次启动实例生效`;
    cancel();
    await refresh();
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    saving.value = false;
  }
}

async function remove(entry: ProviderView) {
  const confirmed = window.confirm(
    `确定删除提供商「${entry.displayName || entry.provider}」吗？\n\n` +
      `它的模型配置会被移除；如果它还引用了密钥，那条密钥也会一起清掉。`,
  );
  if (!confirmed) return;
  try {
    await deleteProvider(entry.provider);
    if (editing.value === entry.provider) cancel();
    await refresh();
  } catch (cause) {
    error.value = errorMessage(cause);
  }
}

/**
 * 从接口拉取模型列表，合并进草稿。
 *
 * 合并策略：以草稿里已有的 id 为准，只追加没见过的——
 * 用户手工改过的窗口/输出上限不能被接口返回值覆盖。
 */
async function discover() {
  const current = draft.value;
  if (!current || discovering.value) return;
  const baseURL = current.baseURL.trim();
  if (!baseURL) {
    discoveryNote.value = "先填写 Base URL";
    return;
  }
  discovering.value = true;
  discoveryNote.value = null;
  error.value = null;
  try {
    const result = await discoverProviderModels({
      baseURL,
      api: current.api,
      apiKeyEnv: current.apiKeyEnv.trim() || undefined,
      // 用户刚输入的密钥优先
      apiKey: current.keyTouched ? current.apiKey : undefined,
    });
    const existing = new Set(current.models.map((model) => model.id.trim()).filter(Boolean));
    let added = 0;
    for (const model of result.models) {
      if (existing.has(model.id)) continue;
      current.models.push(model);
      existing.add(model.id);
      added += 1;
    }
    const parts: string[] = [];
    parts.push(added > 0 ? `已添加 ${added} 个模型` : "模型都已在列表里");
    parts.push(`接口共返回 ${result.models.length} 个`);
    if (result.filledFromTable > 0) {
      parts.push(`其中 ${result.filledFromTable} 个的容量来自内置规格表`);
    }
    if (result.nonChatCount > 0) {
      parts.push(`${result.nonChatCount} 个不是对话模型（已打标签）`);
    }
    discoveryNote.value = parts.join("；");
  } catch (cause) {
    discoveryNote.value = `获取失败：${errorMessage(cause)}`;
  } finally {
    discovering.value = false;
  }
}

/** 对话框里点「仍然保存」。 */
async function confirmSaveWithDefaults() {
  warnDialogOpen.value = false;
  const action = pendingSave;
  pendingSave = null;
  if (action) await action();
}

/** 对话框里点「返回修改」。 */
function backToEdit() {
  warnDialogOpen.value = false;
  pendingSave = null;
}

/** 添加一个空模型行。 */
function addModel() {
  draft.value?.models.push({ id: "", name: "", input: ["text"] });
}

function removeModel(index: number) {
  draft.value?.models.splice(index, 1);
}

/** 模型输入的模态切换。 */
function toggleModality(model: ProviderModel, modality: string) {
  const list = model.input ?? ["text"];
  if (list.includes(modality)) {
    // 至少留一个，否则模型没法接收任何输入。
    if (list.length === 1) return;
    model.input = list.filter((item) => item !== modality);
  } else {
    model.input = [...list, modality];
  }
}

/** 非对话模型的用途标签（视频/向量/语音/图像）。 */
const KIND_LABEL: Record<string, string> = {
  video: "视频模型",
  embedding: "向量模型",
  audio: "语音模型",
  image: "图像模型",
};

/** 取模型的用途标签；对话模型返回 undefined。 */
function kindLabel(model: ProviderModel): string | undefined {
  const kind = model.extra?.kind;
  return typeof kind === "string" ? KIND_LABEL[kind] : undefined;
}

/** 按 route 名派生密钥引用名，与 dsh 的 derivedKeyRef 同义。 */
function deriveKeyRef(route: string): string {
  return `${route.toUpperCase().replace(/[^A-Z0-9]+/g, "_")}_API_KEY`;
}

/** 状态文案：与原版一致，只有需要用户行动的状态才带文字。 */
function stateOf(entry: ProviderView): "ok" | "missing" | "unknown" {
  if (entry.usable) return "ok";
  if (entry.apiKeyEnv && !entry.keyConfigured) return "missing";
  return "unknown";
}

onMounted(refresh);
</script>

<template>
  <div class="dshl-page model-page">
    <header class="dshl-page-head">
      <div>
        <h2>模型</h2>
        <p class="dshl-page-desc">
          填入各提供商的 API 密钥即可使用其模型。这些配置跨实例共享，
          修改后下次启动实例生效。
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

    <p v-if="loading && entries.length === 0" class="dshl-note">正在读取模型提供商…</p>

    <!-- 列表 -->
    <ul v-if="entries.length > 0" class="provider-rows">
      <li
        v-for="entry in entries"
        :key="entry.provider"
        class="provider-row"
        :class="{ 'is-open': editing === entry.provider }"
      >
        <div class="row-head">
          <div class="row-identity">
            <span class="row-name">{{ entry.displayName || entry.provider }}</span>
            <span v-if="editing === entry.provider" class="row-route dshl-mono">
              {{ entry.provider }}
            </span>
            <span class="dshl-tag">自定义</span>
            <!-- 状态点：绿=可用，红+文字=缺少密钥，其余不显示 -->
            <span v-if="stateOf(entry) === 'ok'" class="cred-dot is-ok" title="已配置"></span>
            <template v-else-if="stateOf(entry) === 'missing'">
              <span class="cred-dot is-missing"></span>
              <span class="cred-missing">未配置 API 密钥</span>
            </template>
          </div>
          <div class="row-actions">
            <BaButton
              v-if="editing !== entry.provider"
              variant="ghost"
              angle="0"
              size="sm"
              icon="edit"
              @click="startEdit(entry)"
            >
              编辑
            </BaButton>
            <BaButton
              variant="ghost"
              angle="0"
              size="sm"
              icon="delete"
              class="is-danger"
              @click="remove(entry)"
            >
              删除
            </BaButton>
          </div>
        </div>

        <!-- 就地展开的编辑卡 -->
        <div v-if="editing === entry.provider && draft" class="editor">
          <div class="dshl-field">
            <label class="dshl-label" for="ed-key">API 密钥</label>
            <input
              id="ed-key"
              v-model="draft.apiKey"
              type="password"
              class="dshl-input"
              :placeholder="
                entry.keyConfigured ? '已存有密钥，留空则保持不变' : '粘贴该提供商的 API 密钥'
              "
              :disabled="saving"
              @input="draft.keyTouched = true"
            />
            <span class="dshl-hint">
              密钥存在共享凭据文件里，不会写进 providers 配置。
              <template v-if="draft.apiKeyEnv">
                引用名：<span class="dshl-mono">{{ draft.apiKeyEnv }}</span>
              </template>
            </span>
          </div>

          <!--
            API 地址放在主区而不是高级设置里：dsh 的 pi-ai 只给内置目录里的
            路由默认端点，自定义 route 必须自己声明，缺了 dsh 直接拒绝加载。
            埋进高级设置等于让用户找不到，也无从知道这是必填。
          -->
          <div class="dshl-field">
            <label class="dshl-label" for="ed-base">
              API 地址<abbr class="required-mark" title="必填">*</abbr>
            </label>
            <input
              id="ed-base"
              v-model="draft.baseURL"
              class="dshl-input dshl-mono"
              placeholder="https://api.example.com/v1"
              :aria-invalid="baseURLInvalid || baseURLMissing"
              :disabled="saving"
            />
            <span class="dshl-hint" :class="{ 'is-warn': baseURLMissing || baseURLInvalid }">
              <template v-if="baseURLInvalid">请填以 http:// 或 https:// 开头的地址。</template>
              <template v-else-if="baseURLMissing">
                必填。dsh 只对内置目录里的提供商提供默认地址，自定义的必须自己写，
                否则实例启动后会报 “needs a baseURL”。
              </template>
              <template v-else>该 route 的接口地址，会写进共享 providers 配置。</template>
            </span>
          </div>

          <div class="dshl-field">
            <div class="field-head">
              <span class="dshl-label">模型</span>
              <BaButton
                variant="ghost"
                angle="0"
                size="sm"
                :loading="discovering"
                :disabled="discovering"
                icon="cloud"
                @click="discover"
              >
                {{ discovering ? "获取中…" : "获取模型列表" }}
              </BaButton>
            </div>
            <p v-if="discoveryNote" class="dshl-hint">{{ discoveryNote }}</p>
            <div v-for="(model, index) in draft.models" :key="index" class="model-entry">
              <div class="model-row">
                <input v-model="model.id" class="dshl-input dshl-mono" placeholder="模型 id，如 gpt-5" />
                <input v-model="model.name" class="dshl-input" placeholder="显示名（可选）" />
                <input
                  v-model.number="model.contextWindow"
                  class="dshl-input"
                  type="number"
                  placeholder="默认 1M"
                />
                <input
                  v-model.number="model.maxTokens"
                  class="dshl-input"
                  type="number"
                  placeholder="默认 128K"
                />
                <BaButton
                  variant="secondary"
                  angle="0"
                  size="sm"
                  icon-only
                  icon="delete"
                  aria-label="删除模型"
                  title="删除模型"
                  @click="removeModel(index)"
                />
              </div>
              <div v-if="kindLabel(model)" class="model-kind-row">
                <span class="dshl-tag">{{ kindLabel(model) }}</span>
                <span class="dshl-hint">不是对话模型，dsh 里无法直接选用</span>
              </div>
              <!-- 输入模态：至少要有一个，所以取消最后一个会被忽略 -->
              <div v-else class="model-modalities">
                <label
                  v-for="modality in ['text', 'image']"
                  :key="modality"
                  class="modality-chip"
                  :class="{ 'is-on': (model.input ?? ['text']).includes(modality) }"
                >
                  <input
                    type="checkbox"
                    :checked="(model.input ?? ['text']).includes(modality)"
                    @change="toggleModality(model, modality)"
                  />
                  {{ modality === "text" ? "文本" : "图片" }}
                </label>
              </div>
            </div>
            <BaButton variant="ghost" angle="0" size="sm" icon="plus" @click="addModel">
              添加模型
            </BaButton>
          </div>

          <button
            type="button"
            class="fold-toggle"
            @click="draft.advanced = !draft.advanced"
          >
            <BaIcon name="chevron" :size="18" :class="{ rotated: draft.advanced }" />
            高级设置
          </button>

          <div v-if="draft.advanced" class="advanced-box">
            <div class="dshl-field">
              <label class="dshl-label" for="ed-display">显示名称</label>
              <input
                id="ed-display"
                v-model="draft.displayName"
                class="dshl-input"
                placeholder="留空则显示 route 名"
              />
            </div>
            <div class="dshl-field">
              <label class="dshl-label" for="ed-api">协议</label>
              <select id="ed-api" v-model="draft.api" class="dshl-input">
                <option v-for="item in PROTOCOLS" :key="item.value" :value="item.value">
                  {{ item.label }}
                </option>
              </select>
            </div>
            <div class="dshl-field">
              <label class="dshl-label" for="ed-ref">密钥引用名</label>
              <input
                id="ed-ref"
                v-model="draft.apiKeyEnv"
                class="dshl-input dshl-mono"
                placeholder="如 MY_PROVIDER_API_KEY"
              />
              <span class="dshl-hint">
                留空则该提供商走原生认证，不需要密钥。填写后密钥会存到这个引用名下。
              </span>
            </div>
          </div>

          <div class="editor-footer">
            <BaButton variant="ghost" angle="0" :disabled="saving" @click="cancel">取消</BaButton>
            <BaButton icon="save" :loading="saving" :disabled="!canSave" @click="save">
              {{ saving ? "保存中…" : "保存" }}
            </BaButton>
          </div>
        </div>
      </li>
    </ul>

    <!-- 添加卡 -->
    <div v-if="adding && draft" class="add-card">
      <div class="add-head">
        <span class="add-title">添加模型提供商</span>
        <BaButton
          variant="secondary"
          angle="0"
          size="sm"
          icon-only
          icon="close"
          aria-label="关闭"
          title="关闭"
          @click="cancel"
        />
      </div>

      <div class="dshl-field">
        <label class="dshl-label" for="ad-provider">提供商 ID</label>
        <input
          id="ad-provider"
          v-model="draft.provider"
          class="dshl-input dshl-mono"
          placeholder="小写字母与连字符，如 my-provider"
          :disabled="saving"
        />
        <span class="dshl-hint" :class="{ 'is-warn': routeTaken }">
          <template v-if="routeTaken">这个 ID 已被占用。</template>
          <template v-else>这是请求里选模型用的 route 名，创建后不建议改。</template>
        </span>
      </div>

      <div class="dshl-field">
        <label class="dshl-label" for="ad-display">显示名称</label>
        <input id="ad-display" v-model="draft.displayName" class="dshl-input" placeholder="可选" />
      </div>

      <div class="dshl-field">
        <label class="dshl-label" for="ad-base">
          API 地址<abbr class="required-mark" title="必填">*</abbr>
        </label>
        <input
          id="ad-base"
          v-model="draft.baseURL"
          class="dshl-input dshl-mono"
          placeholder="https://api.example.com/v1"
          :aria-invalid="baseURLInvalid || baseURLMissing"
          :disabled="saving"
        />
        <span class="dshl-hint" :class="{ 'is-warn': baseURLMissing || baseURLInvalid }">
          <template v-if="baseURLInvalid">请填以 http:// 或 https:// 开头的地址。</template>
          <template v-else-if="baseURLMissing">
            必填。自定义 route 必须自己声明接口地址，dsh 不会替它猜。
          </template>
          <template v-else>该 route 的接口地址，会写进共享 providers 配置。</template>
        </span>
      </div>

      <div class="dshl-field">
        <label class="dshl-label" for="ad-api">协议</label>
        <select id="ad-api" v-model="draft.api" class="dshl-input">
          <option v-for="item in PROTOCOLS" :key="item.value" :value="item.value">
            {{ item.label }}
          </option>
        </select>
      </div>

      <div class="dshl-field">
        <label class="dshl-label" for="ad-key">API 密钥</label>
        <input
          id="ad-key"
          v-model="draft.apiKey"
          type="password"
          class="dshl-input"
          placeholder="粘贴密钥"
          :disabled="saving"
          @input="draft.keyTouched = true"
        />
        <span class="dshl-hint">
          引用名留空时自动按提供商 ID 生成（如 my-provider → MY_PROVIDER_API_KEY）。
        </span>
      </div>

      <div class="dshl-field">
        <div class="field-head">
          <span class="dshl-label">模型</span>
          <BaButton
            variant="ghost"
            angle="0"
            size="sm"
            :loading="discovering"
            :disabled="discovering"
            icon="cloud"
            @click="discover"
          >
            {{ discovering ? "获取中…" : "获取模型列表" }}
          </BaButton>
        </div>
        <p v-if="discoveryNote" class="dshl-hint">{{ discoveryNote }}</p>
        <div v-for="(model, index) in draft.models" :key="index" class="model-entry">
          <div class="model-row">
            <input v-model="model.id" class="dshl-input dshl-mono" placeholder="模型 id" />
            <input v-model="model.name" class="dshl-input" placeholder="显示名（可选）" />
            <input
              v-model.number="model.contextWindow"
              class="dshl-input"
              type="number"
              placeholder="默认 1M"
            />
            <input
              v-model.number="model.maxTokens"
              class="dshl-input"
              type="number"
              placeholder="默认 128K"
            />
            <BaButton
              variant="secondary"
              angle="0"
              size="sm"
              icon-only
              icon="delete"
              aria-label="删除模型"
              title="删除模型"
              @click="removeModel(index)"
            />
          </div>
          <div v-if="kindLabel(model)" class="model-kind-row">
            <span class="dshl-tag">{{ kindLabel(model) }}</span>
            <span class="dshl-hint">不是对话模型，dsh 里无法直接选用</span>
          </div>
        </div>
        <BaButton variant="ghost" angle="0" size="sm" icon="plus" @click="addModel">
          添加模型
        </BaButton>
      </div>

      <div class="editor-footer">
        <BaButton variant="ghost" angle="0" :disabled="saving" @click="cancel">取消</BaButton>
        <BaButton icon="save" :loading="saving" :disabled="!canSave" @click="save">
          {{ saving ? "保存中…" : "创建" }}
        </BaButton>
      </div>
    </div>

    <!-- 底部：整行虚线添加按钮 -->
    <button v-else type="button" class="add-button" :disabled="saving" @click="startAdd">
      <BaIcon name="plus" :size="18" />
      添加模型提供商
    </button>

    <p class="dshl-note">
      密钥与提供商配置都跨实例共享。因为启动器用 overlay 注入这些设置，
      实例内 Web 界面的「模型」页会被更高层覆盖而只读，改动请统一在这里做。
    </p>

    <!-- 保存前提示：这些模型会落到默认容量 -->
    <BaDialog
      :open="warnDialogOpen"
      title="有模型会使用默认容量"
      @close="backToEdit"
    >
      <div class="warn-body">
        <p>下面这些模型没有填写上下文窗口或最大输出，保存后会使用 dsh 的默认值：</p>
        <ul class="warn-list">
          <li><strong>上下文窗口 1M</strong>（1,048,576 token）</li>
          <li><strong>最大输出 128K</strong>（131,072 token）</li>
        </ul>
        <p class="warn-models dshl-mono">{{ defaultCapacityModels.join("、") }}</p>
        <p>如果这些模型的真实规格更大或更小，建议先补上再保存。</p>
      </div>

      <template #footer>
        <BaButton variant="secondary" @click="backToEdit">返回修改</BaButton>
        <BaButton variant="accent" @click="confirmSaveWithDefaults">仍然保存</BaButton>
      </template>
    </BaDialog>
  </div>
</template>

<style scoped>
.provider-rows {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin: 0;
  padding: 0;
  list-style: none;
}

/* 列表行：白底平直内容条，展开时换成浅灰内框，成为编辑面 */
.provider-row {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 13px 16px;
  border-radius: 10px;
  background: var(--dshl-surface);
  box-shadow: 0 2px 6px var(--dshl-shadow-soft);
}

.provider-row.is-open {
  background: var(--dshl-surface-2);
  border: 1px solid var(--dshl-line);
  padding: 15px 17px;
}

.row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-height: 28px;
  flex-wrap: wrap;
}

.row-identity {
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
  flex-wrap: wrap;
}

.row-name {
  font-size: 0.98rem;
  font-weight: 800;
  color: var(--dshl-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.row-route {
  font-size: 0.74rem;
  color: var(--dshl-text-muted);
}

.cred-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
}

.cred-dot.is-ok {
  background: #1f9d84;
}

.cred-dot.is-missing {
  background: var(--dshl-danger);
}

.cred-missing {
  font-size: 0.75rem;
  font-weight: 700;
  color: var(--dshl-danger);
}

.row-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: none;
}

.is-danger {
  color: var(--dshl-danger);
}

/* 编辑卡 */
.editor {
  display: flex;
  flex-direction: column;
  gap: 15px;
}

.field-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

/* 必填星号：紧跟标签，不另起一行 */
.required-mark {
  margin-left: 4px;
  color: var(--dshl-danger);
  font-weight: 800;
  text-decoration: none;
  cursor: help;
}

.model-entry {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding-bottom: 11px;
  margin-bottom: 7px;
  border-bottom: 1px solid var(--dshl-line-soft);
}

.model-kind-row {
  display: flex;
  align-items: center;
  gap: 9px;
  padding-left: 2px;
}

.model-modalities {
  display: flex;
  gap: 7px;
  padding-left: 2px;
}

.modality-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 10px;
  border: 1px solid var(--dshl-tag-border);
  border-radius: 999px;
  font-size: 0.72rem;
  color: var(--dshl-text-muted);
  cursor: pointer;
  user-select: none;
  min-height: 30px;
}

.modality-chip.is-on {
  border-color: var(--dshl-cyan);
  color: var(--dshl-note-text);
  background: var(--dshl-note-bg);
}

.modality-chip input {
  position: absolute;
  opacity: 0;
  width: 1px;
  height: 1px;
}

.modality-chip:has(input:focus-visible) {
  outline: 3px solid var(--dshl-focus);
  outline-offset: 2px;
}

/* 模型行：四个输入并排 + 删除按钮 */
.model-row {
  display: grid;
  grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 0.8fr) minmax(0, 0.8fr) 36px;
  gap: 7px;
  align-items: center;
}

@media (max-width: 620px) {
  .model-row {
    grid-template-columns: 1fr 1fr 36px;
  }
}

.fold-toggle {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 9px 0;
  border: none;
  border-top: 1px solid var(--dshl-line-soft);
  background: none;
  color: var(--dshl-text);
  font-size: 0.84rem;
  font-weight: 700;
  cursor: pointer;
  text-align: left;
}

.fold-toggle :deep(svg) {
  transition: transform 160ms ease;
}

.fold-toggle :deep(svg.rotated) {
  transform: rotate(180deg);
}

.advanced-box {
  display: flex;
  flex-direction: column;
  gap: 13px;
  padding: 14px;
  border-radius: 9px;
  background: var(--dshl-surface);
  border: 1px solid var(--dshl-line-soft);
}

.editor-footer {
  display: flex;
  justify-content: flex-end;
  gap: 9px;
  padding-top: 13px;
  border-top: 1px solid var(--dshl-line-soft);
}

/* 添加卡 */
.add-card {
  display: flex;
  flex-direction: column;
  gap: 15px;
  padding: 16px 18px;
  border-radius: 10px;
  background: var(--dshl-surface);
  box-shadow: 0 3px 9px var(--dshl-shadow-weak);
}

.add-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.add-title {
  font-size: 1rem;
  font-weight: 800;
  color: var(--dshl-text);
}

/* 整行虚线：表示「这里还能加一个」 */
.add-button {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 9px;
  width: 100%;
  min-height: 46px;
  border: 1px dashed var(--dshl-line-strong);
  border-radius: 10px;
  background: var(--dshl-surface-translucent);
  color: var(--dshl-text-muted);
  font-size: 0.88rem;
  font-weight: 700;
  cursor: pointer;
  transition:
    background-color 160ms ease,
    color 160ms ease;
}

.add-button:hover {
  background: var(--dshl-surface-3);
  color: var(--dshl-text);
}

.add-button:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.warn-list {
  margin: 8px 0;
  padding-left: 20px;
  line-height: 1.75;
}

.warn-models {
  margin: 8px 0;
  padding: 9px 11px;
  border-radius: 7px;
  background: var(--dshl-note-bg);
  font-size: 0.78rem;
  overflow-wrap: anywhere;
}

@media (prefers-reduced-motion: reduce) {
  .fold-toggle :deep(svg),
  .add-button {
    transition: none;
  }
}
</style>
