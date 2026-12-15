/**
 * Tauri 命令封装。所有与主进程的交互都从这里过，组件里不直接写 invoke 字符串。
 */

import { invoke } from "@tauri-apps/api/core";
import type {
  AvailableVersion,
  ConfigDocument,
  ConfigFile,
  Health,
  InstanceConfig,
  InstanceDraft,
  InstanceInfo,
  InstanceView,
  InstanceTraceKind,
  InstanceTracePage,
  InstanceSessionPage,
  InstanceWorkspace,
  DiscoveryResult,
  InstalledVersion,
  InstalledPlugin,
  PluginDetail,
  ProviderEntry,
  ProvidersView,
  RunningSessionInfo,
  Settings,
  SharedView,
  VersionsView,
} from "../types";

// ── 版本 ────────────────────────────────────────────────────────────────────

export const getVersionsView = () => invoke<VersionsView>("get_versions_view");
export const listAvailableVersions = () => invoke<AvailableVersion[]>("list_available_versions");
export const installVersion = (version: string, allowScripts: boolean) =>
  invoke<InstalledVersion>("install_version", { version, allowScripts });
export const removeVersion = (version: string) => invoke<void>("remove_version", { version });

// ── 实例 ────────────────────────────────────────────────────────────────────

export const listInstances = () => invoke<InstanceView[]>("list_instances");
export const getInstance = (id: string) => invoke<InstanceView>("get_instance", { id });
export const listInstancePlugins = (id: string) => invoke<InstalledPlugin[]>("list_instance_plugins", { id });
export const readInstancePlugin = (id: string, name: string) =>
  invoke<PluginDetail>("read_instance_plugin", { id, name });
export const readInstancePluginImage = (id: string, name: string, path: string) =>
  invoke<string | null>("read_instance_plugin_image", { id, name, path });
export const setInstancePluginEnabled = (id: string, name: string, enabled: boolean) =>
  invoke<void>("set_instance_plugin_enabled", { id, name, enabled });
export const listInstanceConfigs = (id: string) => invoke<ConfigFile[]>("list_instance_configs", { id });
export const readInstanceConfig = (id: string, key: string) =>
  invoke<ConfigDocument>("read_instance_config", { id, key });
export const saveInstanceConfig = (id: string, key: string, revision: string, text: string) =>
  invoke<ConfigDocument>("save_instance_config", { id, key, revision, text });
export const listInstanceConversations = (id: string, query: string, offset: number) =>
  invoke<InstanceSessionPage>("list_instance_conversations", { id, query, offset });
/**
 * 读会话轨迹。第五参可传单个类型字符串（沿用旧 `kind` 参数），也可传类型数组；
 * 数组走 `kinds` 参数，空数组表示全部类型，此时不再附带冗余的 `kind`。
 */
export const readInstanceConversation = (
  id: string,
  sessionId: string,
  offset: number,
  query = "",
  kinds: InstanceTraceKind | "" | readonly InstanceTraceKind[] = "",
) => {
  const base = { id, sessionId, offset, query };
  if (typeof kinds === "string") {
    return invoke<InstanceTracePage>("read_instance_conversation", { ...base, kind: kinds });
  }
  return invoke<InstanceTracePage>("read_instance_conversation", { ...base, kinds: [...kinds] });
};
export const listInstanceWorkspaces = (id: string) =>
  invoke<InstanceWorkspace[]>("list_instance_workspaces", { id });
export const createInstance = (name: string, config: InstanceDraft) =>
  invoke<InstanceInfo>("create_instance", { name, config });
export const updateInstance = (
  id: string,
  payload: { name?: string | null; config?: InstanceConfig | null },
) => invoke<InstanceInfo>("update_instance", { id, name: payload.name ?? null, config: payload.config ?? null });
export const deleteInstance = (id: string) => invoke<void>("delete_instance", { id });

// ── 启动 ────────────────────────────────────────────────────────────────────

export const launchInstance = (id: string) => invoke<{ sessionId: number }>("launch_instance", { id });
export const stopInstance = (id: string) => invoke<void>("stop_instance", { id });
export const stopSession = (sessionId: number) => invoke<void>("stop_session", { sessionId });
export const listRunningSessions = () => invoke<RunningSessionInfo[]>("list_running_sessions");

// ── 共享 ────────────────────────────────────────────────────────────────────

export const getSharedView = () => invoke<SharedView>("get_shared_view");
export const setProviders = (providersYaml: string) => invoke<void>("set_providers", { providersYaml });
export const refreshSharedLogin = () => invoke<boolean>("refresh_shared_login");

// ── 设置与体检 ──────────────────────────────────────────────────────────────

export const getSettings = () => invoke<Settings>("get_settings");
export const setSettings = (settings: Settings) => invoke<void>("set_settings", { settings });
export const checkHealth = () => invoke<Health>("check_health");
export const checkSandbox = () => invoke<boolean>("check_sandbox");
export const openPath = (path: string) => invoke<void>("open_path", { path });
export const openUrl = (url: string) => invoke<void>("open_url", { url });

// ── 模型提供商 ──────────────────────────────────────────────────────────────

/** 读全部提供商条目及密钥状态。 */
export const listProviders = () => invoke<ProvidersView>("list_providers");
/** 新增或更新一个提供商；apiKey 非空时一并写入共享密钥。 */
export const saveProvider = (entry: ProviderEntry, apiKey?: string) =>
  invoke<void>("save_provider", { entry, apiKey: apiKey ?? null });
/** 删除提供者及其密钥引用。 */
export const deleteProvider = (provider: string) =>
  invoke<void>("delete_provider", { provider });
/** 从提供商接口拉取模型列表。apiKey 为空时回落到已存的密钥。 */
export const discoverProviderModels = (args: {
  baseURL: string;
  api: string;
  apiKeyEnv?: string;
  apiKey?: string;
}) =>
  invoke<DiscoveryResult>("discover_provider_models", {
    baseUrl: args.baseURL,
    api: args.api,
    apiKeyEnv: args.apiKeyEnv ?? null,
    apiKey: args.apiKey ?? null,
  });

/** 单独写入/清除一个密钥引用。 */
export const setProviderKey = (reference: string, value: string) =>
  invoke<void>("set_provider_key", { reference, value });

// ── 日志 ────────────────────────────────────────────────────────────────────

/** 读日志文件末尾若干行。 */
export const readLog = (limit?: number) => invoke<string>("read_log", { limit: limit ?? null });
/** 日志文件绝对路径。 */
export const logPath = () => invoke<string>("log_path");

/** 把命令错误统一转成字符串消息。 */
export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
