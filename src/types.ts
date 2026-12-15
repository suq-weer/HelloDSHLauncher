/**
 * 主进程与渲染层共享的数据类型。字段名与 Rust 侧的 serde camelCase 序列化一一对应。
 */

export interface InstalledVersion {
  version: string;
  installedAt: string;
  binPath: string;
  nodeRequirement: string | null;
  scriptsAllowed: boolean;
}

export interface VersionsView {
  installed: InstalledVersion[];
  dataRoot: string;
  registry: string;
}

export interface AvailableVersion {
  version: string;
  nodeRequirement: string | null;
  installed: boolean;
  prerelease: boolean;
}

export interface InstanceConfig {
  version: string;
  profile: string;
  nodePath: string | null;
  sandbox: boolean;
  extraArgs: string[];
  ownProviders: boolean;
  shareCredentials: boolean;
}

/** 新建实例的草稿：布尔项为 null 表示跟随设置里的默认值。 */
export interface InstanceDraft {
  version: string;
  profile: string;
  nodePath: string | null;
  sandbox: boolean | null;
  extraArgs: string[];
  ownProviders: boolean;
  shareCredentials: boolean | null;
}

export interface InstanceInfo {
  id: string;
  name: string;
  createdAt: string;
  path: string;
  config: InstanceConfig;
}

export interface InstanceView extends InstanceInfo {
  running: boolean;
  home: string;
  workspace: string;
  versionReady: boolean;
}

export interface InstalledPlugin {
  name: string;
  version: string | null;
  enabled: boolean;
  title: string | null;
  description: string | null;
}

export interface PluginDetail {
  document: string | null;
  repository: string | null;
  homepage: string | null;
  license: string | null;
}

export interface ConfigFile {
  key: string;
  label: string;
  format: "yaml" | "json";
  exists: boolean;
  editable: boolean;
}

export type ConfigView =
  | { kind: "null"; value: null }
  | { kind: "bool"; value: boolean }
  | { kind: "str" | "number"; value: string }
  | { kind: "seq"; value: ConfigView[] }
  | { kind: "map"; value: { key: string; value: ConfigView }[] };

export interface ConfigDocument {
  key: string;
  format: ConfigFile["format"];
  text: string;
  revision: string;
  exists: boolean;
  view: ConfigView;
}

export interface InstanceSessionRow {
  id: string;
  title: string;
  cwd: string;
  createdAt: number;
  preview: string;
}

interface OffsetPage {
  total: number;
  offset: number;
  hasMore: boolean;
}

export interface InstanceSessionPage extends OffsetPage {
  sessions: InstanceSessionRow[];
}

export type InstanceTraceKind = "user" | "context" | "system" | "assistant" | "toolCall" | "toolResult" | "lifecycle";

export interface InstanceTraceEvent {
  index: number;
  seq: number | null;
  time: number | null;
  turn: number | null;
  step: number | null;
  kind: InstanceTraceKind;
  eventType: string;
  source: string | null;
  label: string | null;
  content: string;
  contentTruncated: boolean;
  raw: string;
  rawTruncated: boolean;
  shadowed: boolean;
  durationMs: number | null;
  firstTokenMs: number | null;
  tokenCount: number | null;
  status: string | null;
}

export interface InstanceTracePage extends OffsetPage {
  events: InstanceTraceEvent[];
  pageSize: number;
}

export interface InstanceWorkspace {
  id: string;
  path: string;
  title: string;
  sessionCount: number;
  createdAt: string;
  updatedAt: string;
}

export interface Settings {
  registry: string;
  nodePath: string | null;
  defaultSandbox: boolean;
  defaultShareCredentials: boolean;
}

/** 一个模型条目，字段对齐 dsh 的 PiAiModelProfile。 */
export interface ProviderModel {
  id: string;
  name?: string;
  contextWindow?: number;
  maxTokens?: number;
  input?: string[];
  /** 未建模字段原样保留（如 reasoningEfforts）。 */
  extra?: Record<string, unknown>;
}

/** 一个模型提供商，字段对齐 dsh 的 PiAiProviderProfile。 */
export interface ProviderEntry {
  /** providers 字典键，也是请求里选的 route id。 */
  provider: string;
  displayName?: string;
  baseURL?: string;
  /** openai-completions / openai-responses / anthropic-messages / google-generative-ai。 */
  api?: string;
  /** 凭证引用名（环境变量风格），密钥存在共享凭据文件里。 */
  apiKeyEnv?: string;
  models?: ProviderModel[];
  extra?: Record<string, unknown>;
}

/** 提供商 + 密钥状态，界面直接渲染。 */
export interface ProviderView extends ProviderEntry {
  /** 引用的密钥是否已存着（不回传密钥本身）。 */
  keyConfigured: boolean;
  /** 按 dsh 口径现在能不能用。 */
  usable: boolean;
}

/** 一次模型探测的结果。 */
export interface DiscoveryResult {
  models: ProviderModel[];
  /** 实际请求的地址，便于用户核对。 */
  url: string;
  /** 其中有多少个的容量是靠内置规格表补的（接口没给）。 */
  filledFromTable: number;
  /** 其中有多少个不是对话模型（视频/向量/语音/图像）。 */
  nonChatCount: number;
}

export interface ProvidersView {
  entries: ProviderView[];
}

export interface SharedView {
  credentialsPath: string;
  providersPath: string;
  loggedIn: boolean;
  providersYaml: string;
}

export interface CheckItem {
  key: string;
  ok: boolean;
  detail?: string;
  problem?: string;
}

export interface Health {
  items: CheckItem[];
  ready: boolean;
}

export interface LaunchReply {
  sessionId: number;
}

export interface RunningSessionInfo {
  sessionId: number;
  instanceId: string;
}

export type SessionStatus = "launching" | "running" | "exited" | "error";

export interface SessionStatePayload {
  sessionId: number;
  instanceId: string;
  status: SessionStatus;
  pid?: number;
  exitCode?: number;
  message?: string;
  url?: string;
}

export interface LogView {
  path: string;
  content: string;
}

export interface SessionLogPayload {
  sessionId: number;
  text: string;
  kind: "system" | "app";
}
