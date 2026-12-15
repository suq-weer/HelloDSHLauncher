/**
 * 运行中实例的会话状态。
 *
 * 生命周期：idle → launching → running → exited / error
 * 进入终态后不自动销毁，由用户在面板里手动关闭。
 *
 * 事件与 TMML 同构：主进程发 `dsh-session-state` 与 `dsh-session-log`，
 * 前端按 sessionId 归集。
 */

import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { reactive, ref } from "vue";
import type { SessionLogPayload, SessionStatePayload, SessionStatus } from "../types";

export interface IslandLogLine {
  text: string;
  kind: "system" | "app";
}

export interface RunningSession {
  /** 前端编号，与后端 sessionId 一致。 */
  id: number;
  instanceId: string;
  instanceName: string;
  version: string;
  status: SessionStatus;
  launchedAt: number;
  endedAt: number | null;
  lastActive: number;
  pid: number | null;
  exitCode: number | null;
  message: string | null;
  /** 解析到的真实访问 URL。 */
  url: string | null;
}

/** 日志保留上限，避免长时间运行吃内存。 */
const MAX_LOG_LINES = 2000;

const sessions = ref<RunningSession[]>([]);
const expandedId = ref<number | null>(null);
const logsBySid = reactive<Record<number, IslandLogLine[]>>({});
/** 会话登记前先到的状态，登记时补挂（主进程事件可能快于命令返回值）。 */
const pendingStates = reactive<Record<number, SessionStatePayload[]>>({});

let unlisteners: UnlistenFn[] = [];
let initializing: Promise<void> | null = null;

/** 终态判定：进入后不再变。 */
export function isTerminal(status: SessionStatus): boolean {
  return status === "exited" || status === "error";
}

export function statusText(status: SessionStatus): string {
  switch (status) {
    case "launching":
      return "启动中";
    case "running":
      return "运行中";
    case "exited":
      return "已停止";
    case "error":
      return "启动失败";
    default:
      return "未启动";
  }
}

/** 状态点样式类。 */
export function statusDotClass(status: SessionStatus): string {
  switch (status) {
    case "launching":
      return "dot-launching";
    case "running":
      return "dot-running";
    case "error":
      return "dot-error";
    default:
      return "dot-idle";
  }
}

/** 会话运行时长（毫秒）。终态用 endedAt 固定。 */
export function sessionElapsedMs(session: RunningSession, now: number): number {
  const end = session.endedAt ?? now;
  return Math.max(0, end - session.launchedAt);
}

function pushLog(sessionId: number, line: IslandLogLine): void {
  const list = logsBySid[sessionId] ?? (logsBySid[sessionId] = []);
  list.push(line);
  if (list.length > MAX_LOG_LINES) list.splice(0, list.length - MAX_LOG_LINES);
}

function applyStateToSession(session: RunningSession, payload: SessionStatePayload): void {
  session.status = payload.status;
  if (payload.status !== "launching") session.message = payload.message ?? null;
  if (payload.pid !== undefined) session.pid = payload.pid;
  if (payload.exitCode !== undefined) session.exitCode = payload.exitCode;
  if (payload.message !== undefined) session.message = payload.message;
  if (payload.url !== undefined) session.url = payload.url;
  if (isTerminal(payload.status)) {
    session.endedAt = Date.now();
  }
}

function applyState(payload: SessionStatePayload): void {
  const existing = sessions.value.find((item) => item.id === payload.sessionId);
  if (!existing) {
    // 会话还没登记：先缓存，registerSession 时补挂。
    const list = pendingStates[payload.sessionId] ?? (pendingStates[payload.sessionId] = []);
    list.push(payload);
    return;
  }
  applyStateToSession(existing, payload);
}

/** 注册事件监听。重复调用安全。 */
export async function initSessionEvents(): Promise<void> {
  if (unlisteners.length > 0) return;
  if (initializing) return initializing;
  initializing = registerListeners();
  try { await initializing; } finally { initializing = null; }
}

async function registerListeners(): Promise<void> {
  const stateUnlisten = await listen<SessionStatePayload>("dsh-session-state", (event) => {
    const payload = event.payload;
    applyState(payload);
    pushLog(payload.sessionId, {
      kind: "system",
      text: `[状态] ${statusText(payload.status)}${
        payload.message ? ` — ${payload.message}` : ""
      }\n`,
    });
  });
  try {
  const logUnlisten = await listen<SessionLogPayload>("dsh-session-log", (event) => {
    const payload = event.payload;
    pushLog(payload.sessionId, { kind: payload.kind, text: payload.text });
  });
  unlisteners = [stateUnlisten, logUnlisten];
  } catch (error) { stateUnlisten(); throw error; }
}

export async function disposeSessionEvents(): Promise<void> {
  for (const unlisten of unlisteners) unlisten();
  unlisteners = [];
}

/** 登记一个新会话。 */
export function registerSession(input: {
  sessionId: number;
  instanceId: string;
  instanceName: string;
  version: string;
}): RunningSession {
  const existing = sessions.value.find((item) => item.id === input.sessionId);
  if (existing) return existing;
  const session = reactive<RunningSession>({
    id: input.sessionId,
    instanceId: input.instanceId,
    instanceName: input.instanceName,
    version: input.version,
    status: "launching",
    launchedAt: Date.now(),
    endedAt: null,
    lastActive: Date.now(),
    pid: null,
    exitCode: null,
    message: null,
    url: null,
  });
  sessions.value = [...sessions.value, session];
  // 补挂登记前已到达的状态事件，保证不丢「running」或「已给 URL」这些关键转折。
  const buffered = pendingStates[input.sessionId];
  if (buffered) {
    for (const payload of buffered) applyStateToSession(session, payload);
    delete pendingStates[input.sessionId];
  }
  return session;
}

/** 把某个会话置顶（最近活跃在最前）。 */
export function promoteSession(id: number): void {
  const session = sessions.value.find((item) => item.id === id);
  if (session) session.lastActive = Date.now();
  sessions.value = [...sessions.value].sort((a, b) => b.lastActive - a.lastActive);
}

/** 展开面板。 */
export function expandSession(id: number): void {
  promoteSession(id);
  expandedId.value = id;
}

/** 收起面板。 */
export function collapseSession(): void {
  expandedId.value = null;
}

/** 关闭一个会话记录（不影响进程）。 */
export function destroySession(id: number): void {
  sessions.value = sessions.value.filter((item) => item.id !== id);
  delete logsBySid[id];
  delete pendingStates[id];
  if (expandedId.value === id) expandedId.value = null;
}

/** 某实例当前是否有会话。 */
export function sessionOfInstance(instanceId: string): RunningSession | undefined {
  return sessions.value.find((item) => item.instanceId === instanceId);
}

export function useRunningStore() {
  return {
    sessions,
    expandedId,
    logsBySid,
    registerSession,
    expandSession,
    collapseSession,
    destroySession,
    promoteSession,
    sessionOfInstance,
    initSessionEvents,
    disposeSessionEvents,
  };
}
