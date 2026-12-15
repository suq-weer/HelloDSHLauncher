<script lang="ts" setup>
/**
 * 新建 / 编辑实例的弹窗。
 *
 * 围栏开关会即时显示 bwrap 是否可用：不可用时禁用并说明原因，不让用户开了却起不来。
 */
import { computed, ref, watch } from "vue";
import BaButton from "./BaButton.vue";
import BaDialog from "./BaDialog.vue";
import { createInstance, errorMessage, updateInstance } from "../libs/ipc";
import type { InstanceConfig, InstanceDraft, InstanceView, InstalledVersion } from "../types";

const props = defineProps<{
  open: boolean;
  instance: InstanceView | null;
  versions: InstalledVersion[];
  sandboxAvailable: boolean;
}>();

const emit = defineEmits<{
  (event: "close"): void;
  (event: "saved"): void;
}>();

const isEdit = computed(() => props.instance !== null);

const name = ref("");
const version = ref("");
const profile = ref("web");
/** null 表示「跟随设置默认」，仅在新建时使用。 */
const sandbox = ref<boolean | null>(null);
const shareCredentials = ref<boolean | null>(null);
const ownProviders = ref(false);
const extraArgs = ref("");
const nodePath = ref("");

const busy = ref(false);
const error = ref<string | null>(null);

/** 打开时按模式初始化表单。 */
watch(
  () => [props.open, props.instance] as const,
  ([open, instance]) => {
    if (!open) return;
    error.value = null;
    if (instance) {
      name.value = instance.name;
      version.value = instance.config.version;
      profile.value = instance.config.profile || "web";
      sandbox.value = instance.config.sandbox;
      shareCredentials.value = instance.config.shareCredentials;
      ownProviders.value = instance.config.ownProviders;
      extraArgs.value = instance.config.extraArgs.join(" ");
      nodePath.value = instance.config.nodePath ?? "";
    } else {
      name.value = "";
      version.value = props.versions[0]?.version ?? "";
      profile.value = "web";
      // 新建时交给后端按设置里的默认值决定
      sandbox.value = null;
      shareCredentials.value = null;
      ownProviders.value = false;
      extraArgs.value = "";
      nodePath.value = "";
    }
  },
  { immediate: true },
);

const canSubmit = computed(() => {
  if (busy.value) return false;
  if (name.value.trim().length === 0) return false;
  if (version.value.trim().length === 0) return false;
  if (sandbox.value === true && !props.sandboxAvailable) return false;
  return true;
});

/**
 * 当前只支持 web。
 *
 * 其余四个 profile 与启动器的进程模型不兼容（详见仓库 .docs/profile-support.md）：
 * headless 跑完即退出、不打印 URL；acp / sdk / sdk-minimal 的 stdout 被协议占用。
 * 禁用而不是删掉，是为了保留将来接入的位置。
 */
const supportedProfiles = ["web"];

async function submit() {
  if (!canSubmit.value) return;
  busy.value = true;
  error.value = null;

  const parsedArgs: string[] = extraArgs.value
    .split(/\s+/)
    .map((item: string) => item.trim())
    .filter((item: string) => item.length > 0);

  try {
    if (props.instance) {
      // 编辑：必须落成明确的布尔值，不能留 null 让后端再次套默认。
      const config: InstanceConfig = {
        version: version.value,
        profile: profile.value.trim() || "web",
        nodePath: nodePath.value.trim() || null,
        sandbox: sandbox.value ?? props.instance.config.sandbox,
        extraArgs: parsedArgs,
        ownProviders: ownProviders.value,
        shareCredentials: shareCredentials.value ?? props.instance.config.shareCredentials,
      };
      await updateInstance(props.instance.id, { name: name.value.trim(), config });
    } else {
      // 新建：null 表示跟随设置里的默认值。
      const draft: InstanceDraft = {
        version: version.value,
        profile: profile.value.trim() || "web",
        nodePath: nodePath.value.trim() || null,
        sandbox: sandbox.value,
        extraArgs: parsedArgs,
        ownProviders: ownProviders.value,
        shareCredentials: shareCredentials.value,
      };
      await createInstance(name.value.trim(), draft);
    }
    emit("saved");
  } catch (cause) {
    error.value = errorMessage(cause);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <BaDialog
    :open="open"
    :title="isEdit ? '编辑实例' : '新建实例'"
    @close="$emit('close')"
  >
    <div class="dshl-field">
      <label class="dshl-label" for="ie-name">实例名</label>
      <input
        id="ie-name"
        v-model="name"
        type="text"
        class="dshl-input"
        placeholder="例如：工作、实验、插件测试"
        :disabled="busy"
      />
      <span class="dshl-hint">同时用作目录名，不能包含路径分隔符。</span>
    </div>

    <div class="dshl-field">
      <label class="dshl-label" for="ie-version">dsh 版本</label>
      <select id="ie-version" v-model="version" class="dshl-input" :disabled="busy">
        <option v-if="versions.length === 0" value="">尚未安装任何版本</option>
        <option v-for="item in versions" :key="item.version" :value="item.version">
          {{ item.version }}
        </option>
      </select>
      <span v-if="versions.length === 0" class="dshl-hint is-warn">
        先去版本页安装一个版本，否则实例无法启动。
      </span>
    </div>

    <div class="dshl-field">
      <label class="dshl-label" for="ie-profile">profile</label>
      <select id="ie-profile" v-model="profile" class="dshl-input" :disabled="busy">
        <option v-for="item in supportedProfiles" :key="item" :value="item">
          {{ item }} — 浏览器界面
        </option>
      </select>
      <span class="dshl-hint">
        目前只支持 web。headless / acp / sdk / sdk-minimal 暂不可用，
        原因见仓库 <span class="dshl-mono">.docs/profile-support.md</span>。
      </span>
    </div>

    <div class="dshl-field">
      <label class="dshl-label" for="ie-node">Node 路径（可选）</label>
      <input
        id="ie-node"
        v-model="nodePath"
        type="text"
        class="dshl-input dshl-mono"
        placeholder="留空则用 PATH 上的 node"
        :disabled="busy"
      />
    </div>

    <div class="dshl-field">
      <label class="dshl-label" for="ie-args">额外启动参数（可选）</label>
      <input
        id="ie-args"
        v-model="extraArgs"
        type="text"
        class="dshl-input dshl-mono"
        placeholder="例如：--port 0 --no-open"
        :disabled="busy"
      />
      <span class="dshl-hint">追加在 dsh 的 profile 参数之后，原样传给 profile 自己的应用。</span>
    </div>

    <div class="switch-block">
      <label class="dshl-switch">
        <input
          type="checkbox"
          role="switch"
          :checked="shareCredentials !== false"
          :disabled="busy"
          @change="shareCredentials = ($event.target as HTMLInputElement).checked"
        />
        <span class="dshl-switch-text">共享账号登录态</span>
      </label>
      <span class="dshl-hint">
        共享的是 `deepseek-account-platform/*` 账号条目；本实例的浏览器会话密钥保持独立。
        <template v-if="!isEdit && shareCredentials === null">（当前跟随设置里的默认值）</template>
      </span>
    </div>

    <div class="switch-block">
      <label class="dshl-switch">
        <input
          type="checkbox"
          role="switch"
          :checked="ownProviders"
          :disabled="busy"
          @change="ownProviders = ($event.target as HTMLInputElement).checked"
        />
        <span class="dshl-switch-text">使用自己的模型提供商</span>
      </label>
      <span class="dshl-hint">关掉时用启动器里的共享模型提供商；开启后忽略共享配置。</span>
    </div>

    <div class="switch-block">
      <label class="dshl-switch">
        <input
          type="checkbox"
          role="switch"
          :checked="sandbox === true"
          :disabled="busy || !sandboxAvailable"
          aria-describedby="instance-sandbox-hint"
          @change="sandbox = ($event.target as HTMLInputElement).checked"
        />
        <span class="dshl-switch-text">启用 bwrap 围栏</span>
      </label>
      <span id="instance-sandbox-hint" class="dshl-hint">
        开启：限制对宿主文件的写入，实例目录和启动器共享目录中的指定位置仍可写；不限制读取或联网。
        关闭：实例仍独立存放数据，但可以按当前系统用户的权限修改外部文件。
        <template v-if="!isEdit && sandbox === null">（当前跟随设置里的默认值）</template>
      </span>
      <span v-if="!sandboxAvailable" class="dshl-hint is-warn">
        本机没有可用的 bubblewrap，无法开启围栏。
      </span>
    </div>

    <p v-if="error" class="dshl-note is-warn">{{ error }}</p>

    <template #footer>
      <BaButton variant="secondary" :disabled="busy" @click="$emit('close')">取消</BaButton>
      <BaButton :loading="busy" :disabled="!canSubmit" @click="submit">
        {{ busy ? "处理中…" : isEdit ? "保存" : "创建" }}
      </BaButton>
    </template>
  </BaDialog>
</template>

<style scoped>
.switch-block {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--dshl-surface-2);
  border: 1px solid var(--dshl-line);
}
</style>
