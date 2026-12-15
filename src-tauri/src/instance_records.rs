//! 单实例会话 / 工作区只读读取。
//!
//! 本模块只从某个实例的 `DSH_HOME`（启动器里是 `<root>/instances/<id>/home`）读数据，
//! 不写任何文件，也不接触 DSH 运行时。DSH 的真实落盘格式（核对自本机 DSH
//! v0.3.0-rc.1 安装包的 docs / 实际 `~/.dsh` 数据）：
//!
//! * 会话日志：`<home>/sessions/<cwd-slug>/<session-id>/session.v4.jsonl.zstd`。
//!   `cwd-slug` 是 cwd 的变换名（如 `--home-xiaosu-Documents-...--`），不能可靠反推，
//!   所以列表遍历所有子目录并读取每个日志的首行 header：
//!   `{"type":"session","version":4,"id":"...","createdAt":<ms>,"cwd":"..."}`。
//!   后续每行是事件：`{"type":"user/message"|"assistant/message"|"session/title"|...,
//!   "seq":n,"time":ms,"data":{...}}`。标题取最后一个 `session/title` 的 `data.title`。
//!   正文在 `data.message.content`（用户消息在 `data.content`）的 `text` 块里。
//! * 工作区：`<home>/storages/workspace.json`，JSON storage domain，`unit.version=2`；
//!   `global.workspaceIds` 给出顺序，`tables.workspaces[id]` 携带 path/title/
//!   sessionIds/createdAt/updatedAt。
//!
//! zstd 解压使用 `zstd` crate 的流式 Decoder（跨平台，不依赖系统 CLI 或动态库），
//! 同时兼容未压缩的 `session.v4.jsonl` / `session.jsonl`。
//! 所有对外结构使用 camelCase，便于 Tauri 直接传给前端。

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use zstd::stream::read::Decoder as ZstdDecoder;

#[path = "instance_trace.rs"]
mod trace;
pub use trace::TracePage;

/// 会话列表每页条数。
pub const SESSION_PAGE_SIZE: usize = 20;

const SESSION_LOG_V4: &str = "session.v4.jsonl.zstd";
const SESSION_LOG_V4_PLAIN: &str = "session.v4.jsonl";
const SESSION_LOG_V1_PLAIN: &str = "session.jsonl";
const WORKSPACE_FILE: &str = "storages/workspace.json";

/// 单个压缩日志上限 32 MiB，解压后上限 128 MiB：挡住异常/恶意大文件。
const MAX_COMPRESSED_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;
/// 最多扫描的会话目录数，防止误选了巨大的 home。
const MAX_SESSION_DIRS: usize = 5000;

// ---------------------------------------------------------------------------
// 对外契约（serde camelCase）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionPage {
    pub sessions: Vec<SessionRow>,
    pub total: usize,
    pub offset: usize,
    pub has_more: bool,
}

/// 会话摘要。`preview` 是首条用户消息正文（截断），不含工具输出/系统提示词。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub id: String,
    pub title: String,
    pub cwd: String,
    /// Unix epoch 毫秒，取自日志首行 header。
    pub created_at: i64,
    pub preview: String,
}

struct MessageRow {
    is_user: bool,
    content: String,
    seq: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRow {
    pub id: String,
    pub path: String,
    pub title: String,
    /// `sessionIds` 长度（含归档条目；归档不会从账本里移除）。
    pub session_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// 路径与名字校验（边界安全）
// ---------------------------------------------------------------------------

/// home 必须是绝对、无 `.`/`..` 段、已存在的规范目录。
fn prepare_home(home: &Path) -> Result<PathBuf> {
    if !home.is_absolute() {
        bail!("home 必须是绝对路径");
    }
    if home
        .components()
        .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        bail!("home 不能包含 . 或 .. 路径段");
    }
    let canonical = home
        .canonicalize()
        .with_context(|| format!("无法解析 home：{}", home.display()))?;
    if !canonical.is_dir() {
        bail!("home 不是目录：{}", home.display());
    }
    Ok(canonical)
}

/// profile / session id 都当作纯标识符，绝不当路径片段用。
fn validate_ident(value: &str, label: &str, max_len: usize) -> Result<()> {
    if value.is_empty() || value.len() > max_len {
        bail!("{label} 长度必须在 1..={max_len} 之间");
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        bail!("{label} 只允许字母、数字、下划线和连字符");
    }
    Ok(())
}

fn prepare_profile(profile: &str) -> Result<()> {
    validate_ident(profile, "profile", 64)
}

fn prepare_session_id(session_id: &str) -> Result<()> {
    validate_ident(session_id, "session_id", 200)
}

fn sessions_root(home: &Path) -> Result<PathBuf> {
    let root = home.join("sessions");
    if !root.exists() {
        // 还没有任何会话是正常情况，返回空结果而不是报错。
        return Ok(root);
    }
    let canonical = root
        .canonicalize()
        .with_context(|| format!("无法解析 sessions 目录：{}", root.display()))?;
    if !canonical.starts_with(home) || !canonical.is_dir() {
        bail!("sessions 目录不在 home 内或不是目录");
    }
    Ok(canonical)
}

fn is_within(base: &Path, target: &Path) -> bool {
    match (base.canonicalize(), target.canonicalize()) {
        (Ok(base), Ok(target)) => target.starts_with(base),
        _ => false,
    }
}

/// 在一个会话目录里找已落盘的日志产物，优先压缩版。绝不跟随符号链接。
fn artifact_in(dir: &Path, sessions_root: &Path) -> Result<Option<PathBuf>> {
    for name in [SESSION_LOG_V4, SESSION_LOG_V4_PLAIN, SESSION_LOG_V1_PLAIN] {
        let candidate = dir.join(name);
        match fs::symlink_metadata(&candidate) {
            Ok(meta) if meta.file_type().is_symlink() => continue,
            Ok(meta) if meta.is_file() => {
                if !is_within(sessions_root, &candidate) {
                    bail!("会话日志路径越界：{}", candidate.display());
                }
                return Ok(Some(candidate));
            }
            _ => continue,
        }
    }
    Ok(None)
}

/// 列出 `home/sessions/<slug>/<session-id>/` 下所有日志产物，路径已排序。
fn all_artifacts(home: &Path) -> Result<Vec<PathBuf>> {
    let root = sessions_root(home)?;
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let mut slugs: Vec<PathBuf> = fs::read_dir(&root)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_dir() && !path.is_symlink())
        .collect();
    slugs.sort();
    for slug in slugs {
        let mut dirs: Vec<PathBuf> = fs::read_dir(&slug)?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.is_dir() && !path.is_symlink())
            .collect();
        dirs.sort();
        for dir in dirs {
            if let Some(artifact) = artifact_in(&dir, &root)? {
                found.push(artifact);
            }
            if found.len() >= MAX_SESSION_DIRS {
                bail!("会话数量超过上限 {MAX_SESSION_DIRS}");
            }
        }
    }
    Ok(found)
}

// ---------------------------------------------------------------------------
// zstd 解压（zstd crate，流式，跨平台）
// ---------------------------------------------------------------------------

/// 流式解压；Decoder 自动处理一个文件里多个连续 zstd frame（DSH 每批一个 frame）。
/// 用 `Take` 限制输出上限，防止解压炸弹。
fn decompress_zstd(data: &[u8]) -> Result<Vec<u8>> {
    let decoder = ZstdDecoder::new(data).context("创建 zstd 解压器失败")?;
    let mut limited = decoder.take(MAX_DECOMPRESSED_BYTES as u64 + 1);
    let mut out = Vec::with_capacity(data.len().saturating_mul(4).min(MAX_DECOMPRESSED_BYTES));
    limited
        .read_to_end(&mut out)
        .context("zstd 解压失败（会话日志可能损坏或不是 zstd）")?;
    if out.len() > MAX_DECOMPRESSED_BYTES {
        bail!("会话日志解压后超过上限 {} 字节", MAX_DECOMPRESSED_BYTES);
    }
    Ok(out)
}

/// 仅供测试使用的 zstd 压缩助手；生产代码不调用。
#[cfg(test)]
fn compress_zstd(data: &[u8]) -> Option<Vec<u8>> {
    zstd::stream::encode_all(data, 3).ok()
}

// ---------------------------------------------------------------------------
// 会话日志解析
// ---------------------------------------------------------------------------

fn read_log(artifact: &Path) -> Result<String> {
    let meta = fs::metadata(artifact)?;
    if meta.len() > MAX_COMPRESSED_BYTES {
        bail!("会话日志过大：{} 字节", meta.len());
    }
    let bytes =
        fs::read(artifact).with_context(|| format!("读取会话日志失败：{}", artifact.display()))?;
    let decoded = if artifact.file_name().and_then(|s| s.to_str()) == Some(SESSION_LOG_V4) {
        decompress_zstd(&bytes)?
    } else {
        bytes
    };
    String::from_utf8(decoded).context("会话日志不是合法 UTF-8")
}

fn json_field<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    value.get(key).filter(|v| !v.is_null())
}

fn as_str(value: Option<&serde_json::Value>) -> Option<&str> {
    value.and_then(|v| v.as_str())
}

/// 从 content 块数组里取所有 text 块的文本（跳过 tool-call / 图片等）。
fn text_of(content: Option<&serde_json::Value>) -> String {
    let Some(blocks) = content.and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for block in blocks {
        if as_str(block.get("type")) == Some("text") {
            if let Some(text) = as_str(block.get("text")) {
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }
    parts.join("\n")
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/// 一次解析得到 header、摘要与全部可见正文消息。
struct ParsedSession {
    id: String,
    title: String,
    cwd: String,
    created_at: i64,
    messages: Vec<MessageRow>,
}

fn replacement(event: &serde_json::Value) -> Option<(u64, u64)> {
    let op = event.get("surfaceOp")?;
    if as_str(op.get("op")) != Some("replace") {
        return None;
    }
    let start = op.get("startSeq")?.as_u64()?;
    let end = op.get("endSeq")?.as_u64()?;
    (start <= end).then_some((start, end))
}

fn shadow_ranges(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1.saturating_add(1) {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

fn is_shadowed(ranges: &[(u64, u64)], seq: Option<u64>) -> bool {
    seq.is_some_and(|seq| {
        let index = ranges.partition_point(|range| range.1 < seq);
        ranges.get(index).is_some_and(|range| range.0 <= seq)
    })
}

fn read_header(log: &str) -> Result<(serde_json::Value, impl Iterator<Item = &str>)> {
    let mut lines = log.lines().filter(|line| !line.trim().is_empty());
    let header: serde_json::Value = match lines.next() {
        Some(line) => serde_json::from_str(line).context("会话日志首行不是合法 JSON")?,
        None => bail!("会话日志为空"),
    };
    if as_str(json_field(&header, "type")) != Some("session") {
        bail!("会话日志首行不是 session header");
    }
    Ok((header, lines))
}

fn parse_session(log: &str) -> Result<ParsedSession> {
    let (header, lines) = read_header(log)?;
    let id = as_str(json_field(&header, "id"))
        .context("session header 缺少 id")?
        .to_string();
    let cwd = as_str(json_field(&header, "cwd")).unwrap_or("").to_string();
    let created_at = json_field(&header, "createdAt")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let mut title = String::new();
    let mut messages: Vec<MessageRow> = Vec::new();
    let mut replacements = Vec::new();

    for line in lines {
        // 单行损坏不应让整个会话从列表消失：跳过坏行。
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let event_type = as_str(json_field(&event, "type")).unwrap_or("");
        let data = json_field(&event, "data");

        // 记录 surface 替换区间（压缩等），用于过滤被遮蔽的历史正文。
        replacements.extend(replacement(&event));

        match event_type {
            "session/title" => {
                if let Some(t) = data.and_then(|d| as_str(json_field(d, "title"))) {
                    title = t.to_string();
                }
            }
            "user/message" | "assistant/message" => {
                let message = trace::message_of(event_type, &event["data"]);
                let is_user = event_type == "user/message";
                if is_user && trace::user_kind(message) != trace::TraceKind::User {
                    continue;
                }
                let text = text_of(message.get("content"));
                if text.trim().is_empty() {
                    // 纯 tool-call 的 assistant 事件没有可展示正文。
                    continue;
                }
                messages.push(MessageRow {
                    is_user,
                    content: text,
                    seq: event["seq"].as_u64(),
                });
            }
            _ => {}
        }
    }

    let ranges = shadow_ranges(replacements);
    messages.retain(|message| !is_shadowed(&ranges, message.seq));

    Ok(ParsedSession {
        id,
        title,
        cwd,
        created_at,
        messages,
    })
}

fn first_user_text(parsed: &ParsedSession) -> String {
    parsed
        .messages
        .iter()
        .find(|message| message.is_user)
        .map(|message| truncate_chars(&message.content, 120))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 对外函数
// ---------------------------------------------------------------------------

/// 会话摘要分页列表。
///
/// 关键词查询范围：会话标题 + 可确认来源的用户输入及助手正文。
/// 不含 system / tool 结果 / tool-call 参数 / 事件 JSON 元数据。大小写不敏感。
/// `offset` 是过滤后结果集的序号，页大小固定为 [`SESSION_PAGE_SIZE`]。
pub fn sessions(home: &Path, profile: &str, query: &str, offset: usize) -> Result<SessionPage> {
    let home = prepare_home(home)?;
    prepare_profile(profile)?;
    let needle = query.trim().to_lowercase();

    // 同一个 id 可能因 cwd 变化出现在多个 slug 目录，按 id 去重、保留较新的。
    let mut unique: HashMap<String, ParsedSession> = HashMap::new();
    for artifact in all_artifacts(&home)? {
        let log = match read_log(&artifact) {
            Ok(log) => log,
            Err(error) => {
                tracing::warn!(path = %artifact.display(), %error, "跳过无法读取的会话日志");
                continue;
            }
        };
        let parsed = match parse_session(&log) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(path = %artifact.display(), %error, "跳过格式不支持的会话日志");
                continue;
            }
        };
        match unique.get(&parsed.id) {
            Some(existing) if existing.created_at >= parsed.created_at => {}
            _ => {
                unique.insert(parsed.id.clone(), parsed);
            }
        }
    }

    let mut rows: Vec<SessionRow> = unique
        .into_values()
        .filter(|parsed| {
            if needle.is_empty() {
                return true;
            }
            let mut haystack = format!("{}\n{}", parsed.title, first_user_text(parsed));
            for message in &parsed.messages {
                haystack.push('\n');
                haystack.push_str(&message.content);
            }
            haystack.to_lowercase().contains(&needle)
        })
        .map(|parsed| {
            // 先算 preview（借 parsed），再移动字段，避免部分移动后借用。
            let preview = first_user_text(&parsed);
            // DSH 的标题折叠在没有 LLM 标题时回退到首条用户提示词，这里保持一致。
            let title = if parsed.title.is_empty() {
                if preview.is_empty() {
                    "未命名会话".into()
                } else {
                    truncate_chars(&preview, 80)
                }
            } else {
                truncate_chars(&parsed.title, 120)
            };
            SessionRow {
                id: parsed.id,
                title,
                cwd: parsed.cwd,
                created_at: parsed.created_at,
                preview,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });

    let total = rows.len();
    let page: Vec<SessionRow> = rows
        .into_iter()
        .skip(offset)
        .take(SESSION_PAGE_SIZE)
        .collect();
    let has_more = offset.saturating_add(page.len()) < total;
    Ok(SessionPage {
        sessions: page,
        total,
        offset,
        has_more,
    })
}

#[cfg(test)]
pub fn conversation(
    home: &Path,
    profile: &str,
    session_id: &str,
    offset: usize,
    query: &str,
    kind: &str,
) -> Result<TracePage> {
    let kinds = if kind.is_empty() {
        Vec::new()
    } else {
        vec![kind.to_string()]
    };
    conversation_with_kinds(home, profile, session_id, offset, query, &kinds)
}

/// 单会话轨迹只读分页：`kinds` 为空时不过滤类型，否则命中任一类型即可；
/// 类型筛选与关键词筛选是 AND 关系，并发生在分页之前。
/// `session_id` 校验后先按目录名定位，再回退到日志 header 中查找。
pub fn conversation_with_kinds(
    home: &Path,
    profile: &str,
    session_id: &str,
    offset: usize,
    query: &str,
    kinds: &[String],
) -> Result<TracePage> {
    let home = prepare_home(home)?;
    prepare_profile(profile)?;
    prepare_session_id(session_id)?;
    let root = sessions_root(&home)?;

    let mut artifact: Option<PathBuf> = None;
    if root.exists() {
        for slug in fs::read_dir(&root)? {
            let slug = slug?.path();
            if !slug.is_dir() || slug.is_symlink() {
                continue;
            }
            let dir = slug.join(session_id);
            if dir.is_dir() && !dir.is_symlink() {
                if let Some(found) = artifact_in(&dir, &root)? {
                    artifact = Some(found);
                    break;
                }
            }
        }
    }
    // 目录名未必等于 header id（例如 slug 变换或历史迁移），再按 header 兜底扫描。
    if artifact.is_none() {
        for candidate in all_artifacts(&home)? {
            let log = match read_log(&candidate) {
                Ok(log) => log,
                Err(_) => continue,
            };
            if log
                .lines()
                .next()
                .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .and_then(|header| as_str(json_field(&header, "id")).map(str::to_string))
                .as_deref()
                == Some(session_id)
            {
                artifact = Some(candidate);
                break;
            }
        }
    }
    let artifact = artifact.ok_or_else(|| anyhow!("找不到会话：{session_id}"))?;
    trace::project_kinds(&read_log(&artifact)?, session_id, offset, query, kinds)
}

/// 工作区列表，顺序取 `global.workspaceIds`。
pub fn workspaces(home: &Path, profile: &str) -> Result<Vec<WorkspaceRow>> {
    let home = prepare_home(home)?;
    prepare_profile(profile)?;
    let path = home.join(WORKSPACE_FILE);
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES && is_within(&home, &path) => {}
        Ok(_) => bail!("工作区存储不是实例内的普通文件或超过 16 MiB"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("无法检查工作区存储"),
    }
    let mut text = String::new();
    fs::File::open(&path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_BYTES {
        bail!("工作区存储超过 16 MiB");
    }
    let storage: serde_json::Value =
        serde_json::from_str(&text).context("工作区存储不是合法 JSON")?;

    let order: Vec<String> = json_field(&storage, "global")
        .and_then(|global| json_field(global, "workspaceIds"))
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let tables = json_field(&storage, "tables").and_then(|v| v.get("workspaces"));

    let mut rows = Vec::new();
    for id in order {
        let Some(record) = tables.and_then(|t| t.get(&id)) else {
            continue;
        };
        let str_field = |key: &str| as_str(json_field(record, key)).unwrap_or("").to_string();
        let session_count = json_field(record, "sessionIds")
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len);
        rows.push(WorkspaceRow {
            id,
            path: str_field("path"),
            title: str_field("title"),
            session_count,
            created_at: str_field("createdAt"),
            updated_at: str_field("updatedAt"),
        });
    }
    Ok(rows)
}

// ---------------------------------------------------------------------------
// fixture 测试：全部在临时目录里构造真实 DSH 落盘格式，不依赖外部数据。
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempHome(PathBuf);
    impl TempHome {
        fn new() -> Self {
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("dshl-records-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("创建临时 home");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// 写一个符合 DSH v4 格式的会话日志（压缩或纯文本）。
        fn session(&self, id: &str, cwd: &str, created_at: i64, lines: &[&str], zstd: bool) {
            let dir = self.0.join("sessions").join("--fixture-slug--").join(id);
            fs::create_dir_all(&dir).expect("创建会话目录");
            let mut log = format!(
                "{{\"type\":\"session\",\"version\":4,\"id\":\"{id}\",\"createdAt\":{created_at},\"cwd\":\"{cwd}\",\"isSeeded\":false}}\n"
            );
            for line in lines {
                log.push_str(line);
                log.push('\n');
            }
            if zstd {
                let compressed = compress_zstd(log.as_bytes()).expect("libzstd 应当可用");
                fs::write(dir.join(SESSION_LOG_V4), compressed).expect("写压缩日志");
            } else {
                fs::write(dir.join(SESSION_LOG_V4_PLAIN), log).expect("写纯文本日志");
            }
        }
    }
    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn title_event(seq: usize, title: &str) -> String {
        format!(
            "{{\"type\":\"session/title\",\"seq\":{seq},\"time\":100,\"data\":{{\"title\":\"{title}\"}}}}"
        )
    }

    fn user_event(seq: usize, text: &str) -> String {
        format!(
            "{{\"type\":\"user/message\",\"seq\":{seq},\"time\":200,\"data\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}],\"role\":\"user\",\"source\":{{\"kind\":\"user\"}}}},\"surfaceOp\":\"append\"}}"
        )
    }

    fn assistant_event(seq: usize, text: &str) -> String {
        format!(
            "{{\"type\":\"assistant/message\",\"seq\":{seq},\"time\":300,\"data\":{{\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}]}}}},\"surfaceOp\":\"append\"}}"
        )
    }

    #[test]
    fn serde_uses_camel_case() {
        let page = SessionPage {
            sessions: vec![SessionRow {
                id: "s1".into(),
                title: "t".into(),
                cwd: "/w".into(),
                created_at: 7,
                preview: "p".into(),
            }],
            total: 1,
            offset: 0,
            has_more: false,
        };
        let value = serde_json::to_value(&page).expect("序列化");
        let row = &value["sessions"][0];
        assert!(row["createdAt"].is_number(), "{value}");
        assert!(value["hasMore"].is_boolean(), "{value}");
        let workspace = serde_json::to_value(WorkspaceRow {
            id: "w".into(),
            path: "/p".into(),
            title: "t".into(),
            session_count: 3,
            created_at: "c".into(),
            updated_at: "u".into(),
        })
        .expect("序列化");
        assert_eq!(workspace["sessionCount"], 3);
    }

    #[test]
    fn sessions_search_paging_and_summary() {
        let home = TempHome::new();
        home.session(
            "session-old",
            "/work/alpha",
            100,
            &[
                &title_event(0, "旧会话 Alpha"),
                &user_event(1, "first old prompt"),
            ],
            false,
        );
        home.session(
            "session-new",
            "/work/beta",
            200,
            &[
                &title_event(0, "新会话 Beta"),
                &user_event(1, "first new prompt"),
                &assistant_event(2, "回答里有 UniqueNeedle 关键词"),
            ],
            false,
        );

        let all = sessions(home.path(), "web", "", 0).expect("列出会话");
        assert_eq!(all.total, 2);
        assert_eq!(all.sessions[0].id, "session-new", "按创建时间倒序");
        assert_eq!(all.sessions[0].preview, "first new prompt");
        assert_eq!(all.sessions[1].cwd, "/work/alpha");

        // 关键词命中标题、首条用户文本与助手正文，大小写不敏感。
        assert_eq!(sessions(home.path(), "web", "beta", 0).unwrap().total, 1);
        assert_eq!(
            sessions(home.path(), "web", "uniqueneedle", 0)
                .unwrap()
                .sessions[0]
                .id,
            "session-new"
        );
        assert_eq!(
            sessions(home.path(), "web", "first old", 0).unwrap().total,
            1
        );
        assert_eq!(
            sessions(home.path(), "web", "not-present", 0)
                .unwrap()
                .total,
            0
        );

        let second = sessions(home.path(), "web", "", 1).expect("第二页");
        assert_eq!(second.offset, 1);
        assert_eq!(second.sessions.len(), 1);
        assert!(!second.has_more);
    }

    #[test]
    fn conversation_keeps_log_only_and_shadowed_events_out_of_summary() {
        let home = TempHome::new();
        home.session(
            "session-conv",
            "/work",
            1,
            &[
                &title_event(0, "对话"),
                &user_event(1, "问题一"),
                &assistant_event(2, "回答一"),
                // 纯 tool-call 的助手消息也属于轨迹。
                "{\"type\":\"assistant/message\",\"seq\":3,\"time\":301,\"data\":{\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"tool-call\",\"name\":\"skill\"}]}},\"surfaceOp\":\"append\"}",
                &user_event(4, "问题二"),
                &assistant_event(5, "回答二"),
                // 压缩替换 seq 1..=2，这两条应从正文里消失。
                "{\"type\":\"compaction/summary\",\"seq\":6,\"time\":6,\"data\":{},\"surfaceOp\":{\"op\":\"replace\",\"startSeq\":1,\"endSeq\":2}}",
            ],
            false,
        );

        let first = conversation(home.path(), "web", "session-conv", 0, "", "").expect("第一页");
        assert_eq!(first.total, 7);
        assert!(first.events[1].shadowed && first.events[2].shadowed);
        assert!(first.events[3].content.contains("skill"));
        assert_eq!(first.events[4].seq, Some(4));
        assert!(!first.events[4].shadowed);
        assert!(!first.has_more);
        let list = sessions(home.path(), "web", "", 0).unwrap();
        assert_eq!(list.sessions[0].preview, "问题二");
        assert_eq!(sessions(home.path(), "web", "问题一", 0).unwrap().total, 0);

        assert_eq!(
            conversation(home.path(), "web", "session-conv", 99, "", "")
                .unwrap()
                .events
                .len(),
            0
        );
        assert!(conversation(home.path(), "web", "missing", 0, "", "").is_err());
    }

    #[test]
    fn session_preview_uses_human_input_instead_of_injection_or_tool_result() {
        let home = TempHome::new();
        home.session(
            "session-mixed", "/work", 1,
            &[
                r#"{"type":"user/message","seq":0,"data":{"role":"user","source":{"kind":"agent-instructions"},"content":[{"type":"text","text":"context-only"}]}}"#,
                r#"{"type":"user/message","seq":1,"data":{"role":"user","content":[{"type":"tool-result","content":[{"type":"text","text":"tool-only"}]}]}}"#,
                &user_event(2, "实际输入"),
            ],
            false,
        );
        let list = sessions(home.path(), "web", "", 0).unwrap();
        assert_eq!(list.sessions[0].title, "实际输入");
        assert_eq!(list.sessions[0].preview, "实际输入");
        for text in ["context-only", "tool-only"] {
            assert_eq!(sessions(home.path(), "web", text, 0).unwrap().total, 0);
            assert_eq!(
                conversation(home.path(), "web", "session-mixed", 0, text, "")
                    .unwrap()
                    .total,
                1
            );
        }
    }

    #[test]
    fn workspaces_read_real_storage_shape() {
        let home = TempHome::new();
        let dir = home.path().join("storages");
        fs::create_dir_all(&dir).unwrap();
        let storage = r#"{
          "unit":{"name":"workspace","version":2},
          "global":{"initialized":true,"workspaceIds":["w2","w1"],
                    "archivedSessionIds":[],"pinnedSessionIds":[]},
          "tables":{"workspaces":{
            "w1":{"path":"/a","title":"Alpha","sessionIds":["s1","s2"],
                  "createdAt":"2026-01-01T00:00:00.000Z","updatedAt":"2026-01-02T00:00:00.000Z"},
            "w2":{"path":"/b","title":"Beta","sessionIds":[],
                  "createdAt":"2026-02-01T00:00:00.000Z","updatedAt":"2026-02-02T00:00:00.000Z"}
          }}
        }"#;
        fs::write(dir.join("workspace.json"), storage).unwrap();
        let rows = workspaces(home.path(), "web").expect("工作区列表");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "w2", "遵循 global.workspaceIds 顺序");
        assert_eq!(rows[0].session_count, 0);
        assert_eq!(rows[1].title, "Alpha");
        assert_eq!(rows[1].session_count, 2);
        assert_eq!(rows[1].created_at, "2026-01-01T00:00:00.000Z");
    }

    #[test]
    fn empty_home_returns_empty_results() {
        let home = TempHome::new();
        assert_eq!(sessions(home.path(), "web", "", 0).unwrap().total, 0);
        assert!(workspaces(home.path(), "web").unwrap().is_empty());
        assert!(conversation(home.path(), "web", "session-x", 0, "", "").is_err());
    }

    #[test]
    fn boundary_checks_reject_traversal() {
        let home = TempHome::new();
        assert!(sessions(Path::new("relative/home"), "web", "", 0).is_err());
        assert!(sessions(home.path(), "../etc", "", 0).is_err());
        assert!(sessions(home.path(), "web/../evil", "", 0).is_err());
        assert!(conversation(home.path(), "web", "../../etc/passwd", 0, "", "").is_err());
        assert!(conversation(home.path(), "web", "session/../x", 0, "", "").is_err());
        assert!(workspaces(home.path(), "").is_err());
    }

    #[test]
    fn malformed_artifact_is_skipped_not_fatal() {
        let home = TempHome::new();
        home.session(
            "session-bad",
            "/work",
            1,
            &["{not json", &user_event(1, "still readable")],
            false,
        );
        let page = sessions(home.path(), "web", "", 0).expect("坏行被跳过");
        assert_eq!(page.total, 1);
        assert_eq!(page.sessions[0].preview, "still readable");
    }

    #[test]
    fn compressed_artifact_roundtrip() {
        if compress_zstd(b"probe").is_none() {
            eprintln!("跳过：本机缺少 libzstd，无法验证压缩 fixture");
            return;
        }
        let home = TempHome::new();
        home.session(
            "session-zstd",
            "/work/compressed",
            42,
            &[
                &title_event(0, "压缩会话"),
                &user_event(1, "compressed prompt"),
            ],
            true,
        );
        let page = sessions(home.path(), "web", "compressed", 0).expect("解压并解析");
        assert_eq!(page.total, 1);
        assert_eq!(page.sessions[0].title, "压缩会话");
        let conversation = conversation(home.path(), "web", "session-zstd", 0, "", "user").unwrap();
        assert_eq!(conversation.events[0].content, "compressed prompt");
    }

    #[test]
    fn conversation_supports_multi_kind_filter_with_keyword_and_total() {
        let home = TempHome::new();
        home.session(
            "session-kinds",
            "/work",
            1,
            &[
                &title_event(0, "多类型"),
                &user_event(1, "alpha user"),
                &assistant_event(2, "alpha assistant"),
                "{\"type\":\"tool/call\",\"seq\":3,\"time\":303,\"data\":{\"callId\":\"c1\",\"name\":\"alpha-tool\",\"arguments\":\"{}\"}}",
                &user_event(4, "beta user"),
            ],
            false,
        );

        let kinds = vec!["user".to_string(), "assistant".to_string()];
        let page = conversation_with_kinds(home.path(), "web", "session-kinds", 0, "alpha", &kinds)
            .expect("多类型筛选");
        assert_eq!(page.total, 2, "类型与关键词 AND 后的总数");
        assert_eq!(
            page.events
                .iter()
                .map(|event| event.content.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha user", "alpha assistant"]
        );
        assert!(!page.has_more);

        // 空 kinds 表示全部类型，仍与关键词 AND。
        let all = conversation_with_kinds(home.path(), "web", "session-kinds", 0, "alpha", &[])
            .expect("全部类型");
        assert_eq!(all.total, 3, "alpha 命中 user、assistant 与 toolCall");

        // 旧单 kind 接口保持兼容。
        let legacy = conversation(home.path(), "web", "session-kinds", 0, "alpha", "toolCall")
            .expect("旧单类型");
        assert_eq!(legacy.total, 1);
        assert_eq!(legacy.events[0].kind, trace::TraceKind::ToolCall);
    }
}
