//! 实例启动会话：PTY 拉起 dsh、实时转发日志、从输出里抓真实 URL、推送状态事件。
//!
//! 与 TMML 的 `launcher.rs` 同构：命令立即返回 `sessionId`，真正的启动流程放到独立线程；
//! 前端只靠事件拿状态与日志，然后点开 URL。
//!
//! 参数顺序是硬约束：`--patch` 必须写在 profile 名之后但在 app 参数之前 —— 启动器只解析
//! 自己认识的前缀选项，遇到第一个不认识的就把它和后面全部交给 app。写错了会得到
//! `error: unknown option '--patch'`。

use std::{
    collections::HashMap,
    io::Read,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    thread,
};

use anyhow::{anyhow, bail, Context, Result};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::{
    dirs,
    redact::redact_url,
    registry::{self, InstanceInfo},
    sandbox, versions,
};

pub const SESSION_STATE_EVENT: &str = "dsh-session-state";
pub const SESSION_LOG_EVENT: &str = "dsh-session-log";

/// 一条运行中的会话。
struct Session {
    id: u64,
    instance_id: String,
    killer: Arc<Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>>,
    /// 用户主动停止标记，用于区分「正常退出」与「被停止」。
    stopping: Arc<AtomicBool>,
    /// 进程是否已经退出。退出后 kill 必然失败，此时再停止应视为已完成。
    exited: Arc<AtomicBool>,
}

static SESSIONS: LazyLock<Mutex<HashMap<u64, Session>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatePayload {
    pub session_id: u64,
    pub instance_id: String,
    /// launching | running | exited | error
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// 解析到的真实访问 URL。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SessionLogPayload {
    pub session_id: u64,
    /// 原始文本，可能含 ANSI 转义，前端负责渲染。
    pub text: String,
    /// system | app
    pub kind: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LaunchReply {
    pub session_id: u64,
}

fn emit_state(app: &AppHandle, payload: SessionStatePayload) {
    if let Err(error) = app.emit(SESSION_STATE_EVENT, &payload) {
        tracing::warn!("发送会话状态事件失败: {error}");
    }
}

fn emit_log(app: &AppHandle, session_id: u64, text: String, kind: &str) {
    if let Err(error) = app.emit(
        SESSION_LOG_EVENT,
        &SessionLogPayload {
            session_id,
            text,
            kind: kind.to_string(),
        },
    ) {
        tracing::warn!("发送会话日志事件失败: {error}");
    }
}

/// 某个实例是否正在运行。
pub fn is_running(instance_id: &str) -> bool {
    SESSIONS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .any(|session| session.instance_id == instance_id)
}

/// 从一行输出里抓出 URL。
///
/// dsh web 的真实输出形如：
/// `dsh web: http://127.0.0.1:43453/?token=...`
pub fn parse_url(line: &str) -> Option<String> {
    let trimmed = strip_ansi(line);
    for token in trimmed.split_whitespace() {
        let token = token.trim_matches(|c: char| matches!(c, ',' | ';' | '"' | '\'' | ')' | '('));
        if token.starts_with("http://") || token.starts_with("https://") {
            return Some(token.to_string());
        }
    }
    None
}

/// 去掉 ANSI 转义序列，避免颜色码干扰匹配。
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' {
            out.push(ch);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            // CSI：一直吞到终止字节（0x40..=0x7e）
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
    }
    out
}

/// 解析 Node 可执行文件：实例配置 > 全局设置 > PATH。
fn resolve_node(info: &InstanceInfo, settings: &registry::Settings) -> String {
    if let Some(path) = info.config.node_path.as_ref().filter(|v| !v.trim().is_empty()) {
        return path.clone();
    }
    if let Some(path) = settings.node_path.as_ref().filter(|v| !v.trim().is_empty()) {
        return path.clone();
    }
    "node".to_string()
}

/// 拼装 dsh 的参数。
///
/// 顺序是硬约束：`--profile <name>` → 启动器选项（`--patch`）→ app 选项。
/// 启动器只解析自己认识的前缀选项，遇到第一个不认识的就把它和后面全部交给 app，
/// 所以 `--patch` 写在 app 参数之后会得到 `error: unknown option '--patch'`。
///
/// web profile 默认补 `--port 0 --no-open`：让系统分配空闲端口（多实例同时跑不抢 3080），
/// 并且不要自动弹浏览器（由用户在界面里点开，token 也在界面里可见）。
fn build_dsh_args(info: &InstanceInfo) -> Vec<String> {
    let mut args = vec!["--profile".to_string(), info.config.profile.clone()];
    for patch in crate::overlays::patches_for(info) {
        args.push("--patch".to_string());
        args.push(patch.to_string_lossy().to_string());
    }

    let extra = &info.config.extra_args;
    // 用户自己指定了端口/开浏览器就尊重用户的选择。
    let has_port = extra.iter().any(|arg| arg == "--port");
    let has_open_flag = extra.iter().any(|arg| arg == "--no-open");
    if info.config.profile == "web" {
        if !has_port {
            args.push("--port".to_string());
            args.push("0".to_string());
        }
        if !has_open_flag {
            args.push("--no-open".to_string());
        }
    }

    args.extend(extra.iter().cloned());
    args
}

/// 启动一个实例。
pub fn launch(app: AppHandle, info: InstanceInfo) -> Result<LaunchReply> {
    if is_running(&info.id) {
        bail!("实例 {} 已在运行", info.name);
    }

    let settings = registry::load()?.settings;
    let bin = versions::require_installed(&info.config.version)?;
    let node = resolve_node(&info, &settings);

    // 启动前把共享账号凭据合并进实例自己的凭据文件。
    let merged = crate::instance::prepare_launch(&info.id)?;
    tracing::debug!(instance = %info.id, merged = merged.is_some(), "启动前凭据准备完成");

    // 刷新 overlay：存量实例的 patch 可能是旧版本的空列表，启动时按当前逻辑重写，
    // 确保 workspace-controller 的 documentsDirectory 覆盖对老实例也生效。
    crate::instance::write_launcher_patch(&info.id, &info.config, &registry::load()?.settings)?;

    let home = dirs::instance_home(&info.id)?;
    let workspace = dirs::instance_workspace(&info.id)?;
    let pnpm_home = dirs::instance_pnpm_home(&info.id)?;
    let documents = dirs::instance_documents(&info.id)?;
    std::fs::create_dir_all(&home)?;
    std::fs::create_dir_all(&workspace)?;
    std::fs::create_dir_all(&pnpm_home)?;
    std::fs::create_dir_all(&documents)?;

    let dsh_args = build_dsh_args(&info);
    // 把 pnpm 的 store/cache/state 全部重定向到实例内，避免沙箱下往宿主 HOME 写而失败。
    // DSH_HOME 是显式设置的，改 HOME 不会干扰 DSH home 解析。
    let pnpm_home_s = pnpm_home.to_string_lossy().to_string();
    let mut env: Vec<(String, String)> = vec![
        ("DSH_HOME".to_string(), home.to_string_lossy().to_string()),
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("HOME".to_string(), pnpm_home_s.clone()),
        ("XDG_DATA_HOME".to_string(), pnpm_home.join("data").to_string_lossy().to_string()),
        ("XDG_CACHE_HOME".to_string(), pnpm_home.join("cache").to_string_lossy().to_string()),
        ("XDG_STATE_HOME".to_string(), pnpm_home.join("state").to_string_lossy().to_string()),
        ("PNPM_HOME".to_string(), pnpm_home.join("bin").to_string_lossy().to_string()),
        ("npm_config_store_dir".to_string(), pnpm_home.join("store").to_string_lossy().to_string()),
    ];

    tracing::info!(
        instance = %info.id,
        version = %info.config.version,
        node = %node,
        bin = %bin.display(),
        home = %home.display(),
        workspace = %workspace.display(),
        args = ?dsh_args,
        "准备启动 dsh"
    );

    // 围栏：只允许 home / workspace / pnpm-home / documents / 共享目录可写。
    let use_sandbox = info.config.sandbox;
    if use_sandbox && !sandbox::available() {
        bail!(sandbox::unavailable_reason());
    }

    let (program, argv) = if use_sandbox {
        // pnpm 12 把 store 操作锁放在 XDG_RUNTIME_DIR。
        // 宿主的运行时目录在围栏内只读，实例自己的 pnpm-home 已经可写。
        let runtime_dir = pnpm_home.join("runtime");
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&runtime_dir)
            .with_context(|| format!("创建实例运行时目录失败（{}）", runtime_dir.display()))?;
        env.push((
            "XDG_RUNTIME_DIR".to_string(),
            runtime_dir.to_string_lossy().into_owned(),
        ));
        let shared = dirs::shared()?;
        let argv = sandbox::build_argv(
            &[home.clone(), workspace.clone(), pnpm_home.clone(), documents.clone(), shared],
            &workspace,
            &env,
            std::path::Path::new(&node),
            &[bin.to_string_lossy().to_string()]
                .into_iter()
                .chain(dsh_args.iter().cloned())
                .collect::<Vec<_>>(),
        )?;
        let program = argv.first().cloned().unwrap_or_else(|| sandbox::BWRAP.to_string());
        tracing::info!(instance = %info.id, "围栏已启用，argv 共 {} 项", argv.len());
        // 完整 argv 只在 debug 级别记：它很长，但排围栏问题时必须能拿到。
        tracing::debug!(instance = %info.id, argv = ?argv, "围栏启动参数");
        (program, argv.into_iter().skip(1).collect::<Vec<_>>())
    } else {
        tracing::warn!(
            instance = %info.id,
            "未启用围栏：dsh 进程与宿主共享文件系统权限"
        );
        (node, {
            let mut full = vec![bin.to_string_lossy().to_string()];
            full.extend(dsh_args.iter().cloned());
            full
        })
    };

    let session_id = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
    let killer_slot: Arc<Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>> = Arc::new(Mutex::new(None));
    let stopping = Arc::new(AtomicBool::new(false));
    let exited = Arc::new(AtomicBool::new(false));
    let exited_thread = exited.clone();

    {
        let mut sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions.insert(
            session_id,
            Session {
                id: session_id,
                instance_id: info.id.clone(),
                killer: killer_slot.clone(),
                stopping: stopping.clone(),
                exited: exited.clone(),
            },
        );
    }

    emit_state(
        &app,
        SessionStatePayload {
            session_id,
            instance_id: info.id.clone(),
            status: "launching".to_string(),
            pid: None,
            exit_code: None,
            message: Some(format!("正在启动 dsh {}", info.config.version)),
            url: None,
        },
    );

    // 真正的启动放到独立线程，命令立即返回。
    let thread_app = app.clone();
    let thread_instance = info.clone();
    let thread_workspace = workspace.clone();
    thread::Builder::new()
        .name(format!("dsh-session-{session_id}"))
        .spawn(move || {
            let outcome = run_session(
                &thread_app,
                session_id,
                &thread_instance,
                &program,
                &argv,
                &env,
                &thread_workspace,
                killer_slot,
                stopping,
                exited_thread,
                use_sandbox,
            );
            if let Err(error) = outcome {
                tracing::warn!("实例 {} 会话结束: {error}", thread_instance.id);
                emit_state(
                    &thread_app,
                    SessionStatePayload {
                        session_id,
                        instance_id: thread_instance.id.clone(),
                        status: "error".to_string(),
                        pid: None,
                        exit_code: None,
                        message: Some(error.to_string()),
                        url: None,
                    },
                );
            }
            // 会话结束后回收账号凭据并注销会话记录。
            if let Err(error) = crate::instance::harvest_credentials(&thread_instance.id) {
                tracing::warn!("回写共享登录态失败: {error}");
            }
            SESSIONS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&session_id);
        })
        .context("创建启动线程失败")?;

    Ok(LaunchReply { session_id })
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    app: &AppHandle,
    session_id: u64,
    info: &InstanceInfo,
    program: &str,
    argv: &[String],
    env: &[(String, String)],
    cwd: &Path,
    killer_slot: Arc<Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>>,
    stopping: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    sandboxed: bool,
) -> Result<()> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 40,
            cols: 160,
            pixel_width: 0,
            pixel_height: 0,
        })
        .context("创建 PTY 失败")?;

    let mut builder = CommandBuilder::new(program);
    for arg in argv {
        builder.arg(arg);
    }
    builder.cwd(cwd);
    for (key, value) in env {
        builder.env(key, value);
    }
    // PTY 里没有真正的终端尺寸时，让程序认为有终端。
    builder.env("COLUMNS", "160");
    builder.env("LINES", "40");

    if sandboxed {
        emit_log(
            app,
            session_id,
            format!("[启动器] 已启用 bwrap 围栏：仅实例目录、工作目录、pnpm-home、documents 与共享目录可写\n"),
            "system",
        );
    } else {
        emit_log(
            app,
            session_id,
            "[启动器] 未启用围栏：进程与宿主共享文件系统权限\n".to_string(),
            "system",
        );
    }
    emit_log(
        app,
        session_id,
        format!(
            "[启动器] DSH_HOME={}\n[启动器] 工作目录={}\n[启动器] pnpm HOME={}\n",
            dirs::instance_home(&info.id)?.display(),
            cwd.display(),
            dirs::instance_pnpm_home(&info.id)?.display(),
        ),
        "system",
    );

    let mut child = pair
        .slave
        .spawn_command(builder)
        .context("拉起 dsh 进程失败")?;
    let pid = child.process_id();
    tracing::info!(
        session_id,
        instance = %info.id,
        pid = ?pid,
        program = %program,
        "dsh 进程已拉起"
    );
    {
        let mut slot = killer_slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *slot = Some(child.clone_killer());
    }

    emit_state(
        app,
        SessionStatePayload {
            session_id,
            instance_id: info.id.clone(),
            status: "running".to_string(),
            pid,
            exit_code: None,
            message: None,
            url: None,
        },
    );

    // 读端放后台线程，主流程只等进程退出。
    //
    // 关键：**不要 join 这个线程**。子进程被 kill 后 PTY master 不一定给 EOF，
    // 读端会一直阻塞在 read()，join 就永远不返回 —— 会话留在表里、实例永远显示
    // 运行中、共享凭据也回收不了。TMML 的 launcher.rs 有同样注释与做法。
    let mut reader = pair.master.try_clone_reader().context("取 PTY 读端失败")?;
    let log_app = app.clone();
    let url_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let url_slot_writer = url_slot.clone();
    let state_instance = info.id.clone();
    let state_app = app.clone();
    thread::Builder::new()
        .name(format!("dsh-pty-{session_id}"))
        .spawn(move || {
            let mut buffer = [0u8; 4096];
            // 行缓冲：PTY 一次 read 可能只给半行，URL 会被切成两段，
            // 直接对每个 chunk 跑 parse_url 会漏掉地址。
            let mut pending = String::new();
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        let chunk = String::from_utf8_lossy(&buffer[..read]).to_string();
                        emit_log(&log_app, session_id, chunk.clone(), "app");

                        pending.push_str(&chunk);
                        // 按行切，最后一段留到下次；单行超过 64 KiB 就丢弃，防止无限增长。
                        while let Some(index) = pending.find('\n') {
                            let line: String = pending.drain(..=index).collect();
                            if url_slot_writer
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .is_none()
                            {
                                if let Some(url) = parse_url(&line) {
                                    let mut slot = url_slot_writer
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                                    if slot.is_none() {
                                        tracing::info!(
                                            session_id,
                                            instance = %state_instance,
                                            url = %redact_url(&url),
                                            "已从 dsh 输出抓到访问地址"
                                        );
                                        *slot = Some(url.clone());
                                        emit_state(
                                            &state_app,
                                            SessionStatePayload {
                                                session_id,
                                                instance_id: state_instance.clone(),
                                                status: "running".to_string(),
                                                pid: None,
                                                exit_code: None,
                                                message: None,
                                                url: Some(url),
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        if pending.len() > 64 * 1024 {
                            pending.clear();
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .context("创建 PTY 读线程失败")?;

    // 只等进程退出；读取线程留在后台尽力转发日志，不参与退出判定。
    let status = child.wait().context("等待 dsh 退出失败")?;
    // 先置位「已退出」：此后任何 stop 请求都应被视为已完成，而不是「结束进程失败」。
    exited.store(true, Ordering::Relaxed);
    tracing::debug!(session_id, "进程已退出，读取线程保持后台运行");

    let exit_code = Some(status.exit_code() as i32);
    let was_stopped = stopping.load(Ordering::Relaxed);
    if was_stopped {
        tracing::info!(session_id, instance = %info.id, "实例被用户停止");
    } else if status.exit_code() == 0 {
        // 退出码 0 但没拿到 URL，多半是 profile 空转（例如 bundles 为空）。
        let had_url = url_slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some();
        if had_url {
            tracing::info!(session_id, instance = %info.id, "实例正常退出");
        } else {
            tracing::error!(
                session_id,
                instance = %info.id,
                "实例退出码为 0 但从未打印访问地址，疑似 profile 未挂载任何插件（检查 profile 的 bundles）"
            );
        }
    } else {
        tracing::error!(
            session_id,
            instance = %info.id,
            exit_code = status.exit_code(),
            "实例异常退出"
        );
    }
    emit_state(
        app,
        SessionStatePayload {
            session_id,
            instance_id: info.id.clone(),
            status: "exited".to_string(),
            pid,
            exit_code,
            message: Some(if was_stopped {
                "已停止".to_string()
            } else {
                format!("进程退出（代码 {}）", status.exit_code())
            }),
            url: None,
        },
    );
    Ok(())
}

/// 停止一个运行中的会话。
///
/// 幂等：进程已经退出时视为「已停止」，返回成功。子进程退出后 killer 必然失效，
/// 此时再 kill 会得到 EINVAL/ESRCH —— 那是已经达成的状态，不是错误。
pub fn stop(session_id: u64) -> Result<()> {
    let (killer, stopping, exited) = {
        let sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| anyhow!("会话 {session_id} 不存在"))?;
        (session.killer.clone(), session.stopping.clone(), session.exited.clone())
    };

    if exited.load(Ordering::Relaxed) {
        tracing::debug!(session_id, "进程已退出，停止请求视为已完成");
        return Ok(());
    }

    stopping.store(true, Ordering::Relaxed);
    let mut slot = killer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match slot.as_mut() {
        Some(killer) => match killer.kill() {
            Ok(()) => {
                tracing::info!(session_id, "已发送终止信号");
                Ok(())
            }
            Err(error) => {
                // kill 失败但进程确实已退出时不算错；否则如实上报。
                if exited.load(Ordering::Relaxed) {
                    tracing::debug!(session_id, "终止信号失败但进程已退出：{error}");
                    Ok(())
                } else {
                    Err(anyhow!("结束进程失败：{error}"))
                }
            }
        },
        None => {
            // 启动线程还没把 killer 放进来：允许稍后再试，不算致命。
            bail!("会话 {session_id} 仍在启动中，请稍后再停止")
        }
    }
}

/// 停止某实例的运行中会话。
pub fn stop_instance(instance_id: &str) -> Result<()> {
    let ids: Vec<u64> = {
        let sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions
            .values()
            .filter(|session| session.instance_id == instance_id)
            .map(|session| session.id)
            .collect()
    };
    if ids.is_empty() {
        bail!("实例没有运行中的会话");
    }
    for id in ids {
        stop(id)?;
    }
    Ok(())
}

/// 应用退出时结束所有会话。
pub fn kill_all() {
    let ids: Vec<u64> = {
        let sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions.keys().copied().collect()
    };
    for id in ids {
        let _ = stop(id);
    }
}

/// 当前会话快照，供前端校准。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RunningSessionInfo {
    pub session_id: u64,
    pub instance_id: String,
}

pub fn running() -> Vec<RunningSessionInfo> {
    SESSIONS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .map(|session| RunningSessionInfo {
            session_id: session.id,
            instance_id: session.instance_id.clone(),
        })
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_startup_line() {
        let line = "dsh web: http://127.0.0.1:43453/?token=frBxL-zLfm_VgXijiZleE2ql5AsfFnT8gdz_ESmZ6j0";
        assert_eq!(
            parse_url(line).as_deref(),
            Some("http://127.0.0.1:43453/?token=frBxL-zLfm_VgXijiZleE2ql5AsfFnT8gdz_ESmZ6j0")
        );
    }

    #[test]
    fn parses_url_after_ansi_colour() {
        let line = "\u{1b}[32mdsh web\u{1b}[0m: \u{1b}[1mhttp://127.0.0.1:3080/\u{1b}[0m";
        assert_eq!(parse_url(line).as_deref(), Some("http://127.0.0.1:3080/"));
    }

    #[test]
    fn ignores_lines_without_url() {
        assert_eq!(parse_url("starting dsh..."), None);
        assert_eq!(parse_url(""), None);
    }

    #[test]
    fn strips_trailing_punctuation() {
        assert_eq!(
            parse_url("see https://example.com/ui/, then open it").as_deref(),
            Some("https://example.com/ui/")
        );
    }

    #[test]
    fn web_profile_gets_port_zero_and_no_open() {
        let info = InstanceInfo {
            id: "demo".into(),
            name: "demo".into(),
            created_at: String::new(),
            path: "instances/demo".into(),
            config: crate::registry::InstanceConfig {
                version: "0.2.3-alpha.4".into(),
                profile: "web".into(),
                ..Default::default()
            },
        };
        let args = build_dsh_args(&info);
        assert!(args.windows(2).any(|pair| pair == ["--port", "0"]), "web 必须用端口 0");
        assert!(args.contains(&"--no-open".to_string()), "web 必须不自动开浏览器");
    }

    #[test]
    fn user_port_choice_is_respected() {
        let info = InstanceInfo {
            id: "demo".into(),
            name: "demo".into(),
            created_at: String::new(),
            path: "instances/demo".into(),
            config: crate::registry::InstanceConfig {
                version: "0.2.3-alpha.4".into(),
                profile: "web".into(),
                extra_args: vec!["--port".into(), "8080".into()],
                ..Default::default()
            },
        };
        let args = build_dsh_args(&info);
        // 不能出现两个 --port
        assert_eq!(args.iter().filter(|a| *a == "--port").count(), 1);
        assert!(args.contains(&"8080".to_string()));
    }

    #[test]
    fn non_web_profile_gets_no_web_flags() {
        let info = InstanceInfo {
            id: "demo".into(),
            name: "demo".into(),
            created_at: String::new(),
            path: "instances/demo".into(),
            config: crate::registry::InstanceConfig {
                version: "0.2.3-alpha.4".into(),
                profile: "headless".into(),
                ..Default::default()
            },
        };
        let args = build_dsh_args(&info);
        assert!(!args.contains(&"--port".to_string()));
        assert!(!args.contains(&"--no-open".to_string()));
    }

    #[test]
    fn patch_flag_comes_right_after_profile() {
        let info = InstanceInfo {
            id: "demo".into(),
            name: "demo".into(),
            created_at: String::new(),
            path: "instances/demo".into(),
            config: crate::registry::InstanceConfig {
                version: "0.2.3-alpha.4".into(),
                profile: "web".into(),
                extra_args: vec!["--port".into(), "0".into()],
                ..Default::default()
            },
        };
        let args = build_dsh_args(&info);
        // 前两个字必须是 --profile web
        assert_eq!(&args[0], "--profile");
        assert_eq!(&args[1], "web");
        // 任何 --patch 都必须出现在 extra_args（app 参数）之前
        let first_app_arg = args.iter().position(|a| a == "--port");
        let last_patch = args.iter().rposition(|a| a == "--patch");
        if let (Some(app), Some(patch)) = (first_app_arg, last_patch) {
            assert!(patch < app, "--patch 必须排在 app 参数之前");
        }
    }
}
