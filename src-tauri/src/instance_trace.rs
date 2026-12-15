//! Read-only projection of durable DSH session events. Do not infer a human
//! sender from the model-facing role, or replay any logged content.

use std::collections::HashMap;

use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::Value;

use super::{is_shadowed, read_header, replacement, shadow_ranges};

const PAGE_SIZE: usize = 60;
const RAW_LIMIT: usize = 24 * 1024;
const CONTENT_LIMIT: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TraceKind {
    User,
    Context,
    System,
    Assistant,
    ToolCall,
    ToolResult,
    Lifecycle,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracePage {
    pub events: Vec<TraceEvent>,
    pub total: usize,
    pub offset: usize,
    pub has_more: bool,
    pub page_size: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceEvent {
    pub index: usize,
    pub seq: Option<u64>,
    pub time: Option<i64>,
    pub turn: Option<u64>,
    pub step: Option<u64>,
    pub kind: TraceKind,
    pub event_type: String,
    pub source: Option<String>,
    pub label: Option<String>,
    pub content: String,
    pub content_truncated: bool,
    pub raw: String,
    pub raw_truncated: bool,
    pub shadowed: bool,
    pub duration_ms: Option<i64>,
    pub first_token_ms: Option<i64>,
    pub token_count: Option<u64>,
    pub status: Option<String>,
}

pub(super) fn message_of<'a>(event_type: &str, data: &'a Value) -> &'a Value {
    if event_type == "user/message" && data.get("content").is_some() {
        data
    } else {
        data.get("message")
            .filter(|message| message.is_object())
            .unwrap_or(data)
    }
}

fn source_kind(value: &Value) -> Option<&str> {
    value["source"]["kind"]
        .as_str()
        .or_else(|| value["source"].as_str())
}

fn blocks(content: &Value) -> impl Iterator<Item = &Value> {
    content.as_array().into_iter().flatten()
}

pub(super) fn user_kind(message: &Value) -> TraceKind {
    // Older tool results could still carry role:"user" and use a nested
    // tool-result block. Structural metadata wins over the model-facing role.
    let source = source_kind(message);
    if source == Some("tool")
        || message["role"] == "tool"
        || blocks(&message["content"]).any(|block| block["type"] == "tool-result")
    {
        TraceKind::ToolResult
    } else if matches!(source, Some("system" | "system-prompt")) || message["role"] == "system" {
        TraceKind::System
    } else if source == Some("user") {
        TraceKind::User
    } else {
        // Released logs record source.kind. Missing/unknown provenance is not
        // proof that a human sent the message.
        TraceKind::Context
    }
}

fn classify(event_type: &str, message: &Value) -> TraceKind {
    match event_type {
        "user/message" => user_kind(message),
        "developer/message" | "request/context" => TraceKind::Context,
        "system/message" => TraceKind::System,
        "assistant/message" | "assistant/attempt" => TraceKind::Assistant,
        "tool/call" | "tool/ptc-dispatch-start" => TraceKind::ToolCall,
        "tool/result" | "tool/ptc-dispatch" => TraceKind::ToolResult,
        _ => TraceKind::Lifecycle,
    }
}

fn kind_name(kind: TraceKind) -> &'static str {
    match kind {
        TraceKind::User => "user",
        TraceKind::Context => "context",
        TraceKind::System => "system",
        TraceKind::Assistant => "assistant",
        TraceKind::ToolCall => "toolCall",
        TraceKind::ToolResult => "toolResult",
        TraceKind::Lifecycle => "lifecycle",
    }
}

fn accepts(kinds: &[String], kind: TraceKind) -> bool {
    kinds.is_empty() || kinds.iter().any(|filter| filter == kind_name(kind))
}

fn prefix(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Default)]
struct Preview {
    text: String,
    truncated: bool,
}

impl Preview {
    fn push(&mut self, text: &str) {
        if self.truncated || text.is_empty() {
            return;
        }
        if !self.text.is_empty() && self.text.len() < CONTENT_LIMIT {
            self.text.push('\n');
        }
        let part = prefix(text, CONTENT_LIMIT - self.text.len());
        self.text.push_str(part);
        self.truncated = part.len() < text.len();
    }

    fn content(&mut self, value: &Value, allow_nested_result: bool) {
        if let Some(text) = value.as_str() {
            self.push(text);
        }
        for block in blocks(value) {
            match block["type"].as_str() {
                Some("text") => self.push(block["text"].as_str().unwrap_or_default()),
                Some("reasoning") => {
                    if let Some(text) = block["text"].as_str().filter(|text| !text.is_empty()) {
                        self.push("[推理]");
                        self.push(text);
                    }
                }
                Some("tool-call") => {
                    self.push("[工具调用]");
                    self.push(block["name"].as_str().unwrap_or_default());
                    self.push(block["arguments"].as_str().unwrap_or_default());
                }
                Some("tool-result") if allow_nested_result => {
                    self.content(&block["content"], false)
                }
                Some("image") => self.push("[图片附件]"),
                Some(kind) => self.push(&format!("[{}]", prefix(kind, 120))),
                None => {}
            }
        }
    }
}

fn elapsed(start: Option<i64>, end: Option<i64>) -> Option<i64> {
    end?.checked_sub(start?).filter(|delta| *delta >= 0)
}

fn first_token_time(stream: &Value) -> Option<i64> {
    stream.as_array()?.iter().find_map(|record| {
        let values = match record["type"].as_str()? {
            "text-chunks" | "reasoning-chunks" => &record["texts"],
            "tool-call-chunks" if record["name"].is_string() => return record["time0"].as_i64(),
            "tool-call-chunks" => &record["args"],
            "chunk" => {
                let chunk = &record["chunk"];
                let text = match chunk["type"].as_str()? {
                    "text-delta" | "reasoning-delta" => &chunk["text"],
                    "tool-call-delta" if chunk["name"].is_string() => {
                        return record["time"].as_i64()
                    }
                    "tool-call-delta" => &chunk["argumentsDelta"],
                    _ => return None,
                };
                return text
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .and_then(|_| record["time"].as_i64());
            }
            _ => return None,
        };
        let mut time = record["time0"].as_i64()?;
        for (index, chunk) in values.as_array()?.iter().enumerate() {
            if index > 0 {
                time = time.checked_add(record["dt"][index - 1].as_i64()?)?;
            }
            if chunk.as_str().is_some_and(|text| !text.is_empty()) {
                return Some(time);
            }
        }
        None
    })
}

#[derive(Default)]
struct Position {
    turn: Option<u64>,
    step: Option<u64>,
    turn_start: Option<i64>,
    step_start: Option<i64>,
    calls: HashMap<String, (Option<String>, Option<i64>)>,
    sub_calls: HashMap<String, Option<i64>>,
}

#[cfg(test)]
pub(super) fn project(
    log: &str,
    session_id: &str,
    offset: usize,
    query: &str,
    filter: &str,
) -> Result<TracePage> {
    let kinds = if filter.is_empty() {
        Vec::new()
    } else {
        vec![filter.to_string()]
    };
    project_kinds(log, session_id, offset, query, &kinds)
}

pub(super) fn project_kinds(
    log: &str,
    session_id: &str,
    offset: usize,
    query: &str,
    kinds: &[String],
) -> Result<TracePage> {
    let (header, lines) = read_header(log)?;
    if header["id"].as_str() != Some(session_id) {
        bail!("会话 id 不匹配：期望 {session_id}");
    }
    let needle = query
        .trim()
        .chars()
        .take(200)
        .collect::<String>()
        .to_lowercase();
    let mut position = Position::default();
    let mut rows = Vec::new();
    let mut replacements = Vec::new();
    let mut total = 0;

    for (index, line) in lines.enumerate() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(event_type) = event["type"].as_str() else {
            continue;
        };
        let data = &event["data"];
        let message = message_of(event_type, data);
        let kind = classify(event_type, message);
        let seq = event["seq"].as_u64();
        let time = event["time"].as_i64();
        let source = source_kind(message).or_else(|| source_kind(data));
        replacements.extend(replacement(&event));

        if event_type == "turn/start" {
            position = Position {
                turn: data["turn"].as_u64(),
                turn_start: time,
                ..Position::default()
            };
        } else if event_type == "step/start" {
            if let Some(turn) = data["turn"].as_u64() {
                if position.turn != Some(turn) {
                    position.turn = Some(turn);
                    position.turn_start = None;
                }
            }
            position.step = data["step"].as_u64();
            position.step_start = time;
            position.calls.clear();
            position.sub_calls.clear();
        }
        let turn = data["turn"].as_u64().or(position.turn);
        let fallback_step = if turn == position.turn && event_type != "turn/end" {
            position.step
        } else {
            None
        };
        let step = data["step"].as_u64().or(fallback_step);
        let mut duration_ms = None;
        let mut first_token_ms = None;
        let mut label = data["name"]
            .as_str()
            .or_else(|| message["source"]["name"].as_str())
            .or_else(|| message["source"]["model"].as_str())
            .map(|text| prefix(text, 400).to_owned());

        match event_type {
            "turn/end" => {
                if turn.is_some() && turn == position.turn {
                    duration_ms = elapsed(position.turn_start, time);
                }
                position = Position::default();
            }
            "step/end" => {
                if step.is_some() && step == position.step && turn == position.turn {
                    duration_ms = elapsed(position.step_start, time);
                }
                position.step = None;
                position.step_start = None;
                position.calls.clear();
                position.sub_calls.clear();
            }
            "session/end-seed" => position = Position::default(),
            "assistant/message" | "assistant/attempt"
                if step.is_some() && step == position.step && turn == position.turn =>
            {
                duration_ms = elapsed(position.step_start, time);
                first_token_ms = elapsed(position.step_start, first_token_time(&data["stream"]))
                    .filter(|first| duration_ms.is_some_and(|duration| *first <= duration));
            }
            "tool/call" => {
                if let Some(id) = data["callId"].as_str() {
                    position.calls.insert(id.to_owned(), (label.clone(), time));
                }
            }
            "tool/ptc-dispatch-start" => {
                if let Some(id) = data["subCallId"].as_str() {
                    position.sub_calls.insert(id.to_owned(), time);
                }
            }
            "tool/ptc-dispatch" => {
                let start = data["subCallId"]
                    .as_str()
                    .and_then(|id| position.sub_calls.remove(id))
                    .flatten();
                duration_ms = elapsed(start, time);
            }
            _ if kind == TraceKind::ToolResult => {
                let id = message["toolCallId"]
                    .as_str()
                    .or_else(|| message["source"]["callId"].as_str())
                    .or_else(|| data["callId"].as_str())
                    .or_else(|| {
                        blocks(&message["content"]).find_map(|block| block["toolCallId"].as_str())
                    });
                if let Some((name, start)) = id.and_then(|id| position.calls.remove(id)) {
                    label = label.or(name);
                    duration_ms = elapsed(start, time);
                }
            }
            _ => {}
        }

        if !accepts(kinds, kind) {
            continue;
        }
        let mut preview = Preview::default();
        if !needle.is_empty() {
            // Decoded previews can match strings escaped in the JSONL.
            fill_preview(&mut preview, event_type, kind, data, message);
            if !preview.text.to_lowercase().contains(&needle)
                && !label
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
                && !line.to_lowercase().contains(&needle)
            {
                continue;
            }
        }
        total += 1;
        if total <= offset || rows.len() == PAGE_SIZE {
            continue;
        }

        if needle.is_empty() {
            fill_preview(&mut preview, event_type, kind, data, message);
        }
        let raw = prefix(line, RAW_LIMIT);
        let status = if event_type == "turn/end" {
            data["reason"]["kind"]
                .as_str()
                .or_else(|| data["reason"].as_str())
        } else if kind == TraceKind::ToolResult
            && (event_type == "tool/result" || message.get("content").is_some())
        {
            Some(
                if message["isError"] == true
                    || data["error"].is_object()
                    || blocks(&message["content"])
                        .any(|block| block["type"] == "tool-result" && block["isError"] == true)
                {
                    "error"
                } else {
                    "completed"
                },
            )
        } else if data["interrupted"] == true {
            Some("interrupted")
        } else {
            None
        };
        rows.push((
            TraceEvent {
                index,
                seq,
                time,
                turn,
                step,
                kind,
                event_type: prefix(event_type, 400).to_owned(),
                source: source.map(|text| prefix(text, 400).to_owned()),
                label,
                content: preview.text,
                content_truncated: preview.truncated,
                raw: raw.to_owned(),
                raw_truncated: raw.len() < line.len(),
                shadowed: false,
                duration_ms,
                first_token_ms,
                token_count: data["usage"]["outputTokens"].as_u64(),
                status: status.map(|text| prefix(text, 120).to_owned()),
            },
            event.get("surfaceOp").is_some()
                || matches!(
                    event_type,
                    "user/message"
                        | "system/message"
                        | "developer/message"
                        | "assistant/message"
                        | "tool/result"
                ),
        ));
    }
    let ranges = shadow_ranges(replacements);
    let events: Vec<_> = rows
        .into_iter()
        .map(|(mut row, on_surface)| {
            row.shadowed = on_surface && is_shadowed(&ranges, row.seq);
            row
        })
        .collect();
    Ok(TracePage {
        has_more: offset.saturating_add(events.len()) < total,
        events,
        total,
        offset,
        page_size: PAGE_SIZE,
    })
}

fn fill_preview(
    preview: &mut Preview,
    event_type: &str,
    kind: TraceKind,
    data: &Value,
    message: &Value,
) {
    preview.content(&message["content"], true);
    if kind == TraceKind::ToolCall {
        if let Some(arguments) = data.get("arguments") {
            if let Some(text) = arguments.as_str() {
                preview.push(text);
            } else if !arguments.is_null() {
                preview.push(&arguments.to_string());
            }
        }
    }
    if preview.text.is_empty() {
        for field in ["title", "text", "summary", "reason", "cwd", "path"] {
            if let Some(text) = data[field].as_str() {
                preview.push(text);
                break;
            }
        }
    }
    if preview.text.is_empty() {
        preview.push(match event_type {
            "assistant/message" => "（没有文本正文）",
            "assistant/attempt" => "模型尝试未生成可保留的回复",
            "turn/start" => "轮次开始",
            "turn/end" => data["reason"]["kind"].as_str().unwrap_or("轮次结束"),
            "step/start" => "步骤开始",
            "step/end" => "步骤结束",
            "request/header" => "模型请求配置",
            _ => "",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn log(events: Vec<Value>) -> String {
        let mut log = json!({"type": "session", "id": "trace"}).to_string();
        for (seq, mut event) in events.into_iter().enumerate() {
            event["seq"] = json!(seq);
            event["time"] = json!(1000 + seq * 10);
            log.push('\n');
            log.push_str(&event.to_string());
        }
        log
    }

    #[test]
    fn classifies_provenance_and_pairs_tools_before_filtering() {
        let log = log(vec![
            json!({"type":"turn/start","data":{"turn":3}}),
            json!({"type":"user/message","data":{"role":"user","source":{"kind":"user"},"content":[{"type":"text","text":"a tool result in prose"}]}}),
            json!({"type":"user/message","data":{"role":"user","source":{"kind":"agent-instructions"},"content":[{"type":"text","text":"context-only"}]}}),
            json!({"type":"user/message","data":{"role":"user","content":[{"type":"text","text":"unknown provenance"}]}}),
            json!({"type":"system/message","data":{"message":{"role":"system","source":{"kind":"system-prompt"},"content":[{"type":"text","text":"system text"}]}}}),
            json!({"type":"developer/message","data":{"message":{"role":"developer","content":[]}}}),
            json!({"type":"step/start","data":{"turn":3,"step":2}}),
            json!({"type":"assistant/message","data":{"usage":{"outputTokens":7},"message":{"content":[]},"stream":[{"type":"text-chunks","time0":1061,"dt":[4],"texts":["","hi"]}]}}),
            json!({"type":"tool/call","data":{"callId":"a","name":"reader","arguments":"{}"}}),
            json!({"type":"tool/ptc-dispatch-start","data":{"subCallId":"sub","name":"nested"}}),
            json!({"type":"tool/ptc-dispatch","data":{"subCallId":"sub","name":"nested","isError":true,"content":[{"type":"text","text":"nested result"}]}}),
            json!({"type":"tool/result","data":{"message":{"role":"tool","toolCallId":"a","content":[{"type":"text","text":"read result"}],"source":{"kind":"tool","callId":"a"}}}}),
            json!({"type":"user/message","data":{"role":"user","content":[{"type":"tool-result","isError":true,"content":[{"type":"text","text":"legacy result"}]}]}}),
            json!({"type":"step/end","data":{"turn":3,"step":2}}),
            json!({"type":"turn/end","data":{"turn":3,"reason":{"kind":"completed"}}}),
        ]);
        let result = project(&log, "trace", 0, "", "").unwrap();
        let events = result.events;
        assert_eq!(
            events.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [
                TraceKind::Lifecycle,
                TraceKind::User,
                TraceKind::Context,
                TraceKind::Context,
                TraceKind::System,
                TraceKind::Context,
                TraceKind::Lifecycle,
                TraceKind::Assistant,
                TraceKind::ToolCall,
                TraceKind::ToolCall,
                TraceKind::ToolResult,
                TraceKind::ToolResult,
                TraceKind::ToolResult,
                TraceKind::Lifecycle,
                TraceKind::Lifecycle,
            ]
        );
        assert!(events[3].source.is_none());
        assert_eq!(events[7].token_count, Some(7));
        assert_eq!(events[7].duration_ms, Some(10));
        assert_eq!(events[7].first_token_ms, Some(5));
        assert_eq!(events[10].duration_ms, Some(10));
        assert_eq!(events[10].status.as_deref(), Some("error"));
        assert_eq!(events[12].content, "legacy result");
        assert_eq!(events[12].duration_ms, None);
        assert_eq!(events[13].duration_ms, Some(70));
        let matched = project(&log, "trace", 0, "READER", "toolResult").unwrap();
        assert_eq!(matched.total, 1);
        assert_eq!(matched.events[0].duration_ms, Some(30));
        assert_eq!(matched.events[0].step, Some(2));
        assert_eq!(
            serde_json::to_value(&matched).unwrap()["events"][0]["kind"],
            "toolResult"
        );
    }

    #[test]
    fn paginates_global_search_and_bounds_payload_at_utf8_boundaries() {
        let mut events = (0..PAGE_SIZE)
            .map(|_| json!({"type":"step/start"}))
            .collect::<Vec<_>>();
        events.push(
            json!({"type":"assistant/message","data":{"message":{"content":[{
                "type":"text","text":format!("{} Needle after preview", "轨".repeat(RAW_LIMIT))
            }]}}}),
        );
        let log = log(events);
        let page = project(&log, "trace", 0, "", "").unwrap();
        assert_eq!(page.events.len(), PAGE_SIZE);
        assert!(page.has_more);
        let second = project(&log, "trace", page.page_size, "", "").unwrap();
        assert_eq!(second.events[0].seq, Some(PAGE_SIZE as u64));
        let matched = project(&log, "trace", 0, "Needle after preview", "assistant").unwrap();
        assert_eq!(matched.total, 1);
        let event = &matched.events[0];
        assert!(event.raw_truncated && event.content_truncated);
        assert!(event.raw.len() <= RAW_LIMIT && event.content.len() <= CONTENT_LIMIT);
        assert!(!matched.has_more);
        assert!(project(&log, "another", 0, "", "").is_err());
    }

    #[test]
    fn filters_multiple_kinds_with_keyword_and_paginates_after_filtering() {
        // 混入大量无关事件，确保类型过滤发生在分页之前。
        let mut events = Vec::new();
        events.push(json!({"type":"turn/start","data":{"turn":1}}));
        for index in 0..(PAGE_SIZE + 5) {
            events.push(json!({"type":"step/start","data":{"turn":1,"step":index + 1}}));
        }
        for index in 0..(PAGE_SIZE + 3) {
            events.push(json!({"type":"user/message","data":{
                "role":"user","source":{"kind":"user"},
                "content":[{"type":"text","text":format!("needle user {index}")}]
            }}));
        }
        for index in 0..4 {
            events.push(json!({"type":"assistant/message","data":{
                "message":{"role":"assistant","content":[{"type":"text","text":format!("needle assistant {index}")}]}
            }}));
        }
        events.push(json!({"type":"user/message","data":{
            "role":"user","source":{"kind":"user"},
            "content":[{"type":"text","text":"no match here"}]
        }}));
        let log = log(events);

        let kinds = vec!["user".to_string(), "assistant".to_string()];
        let first = project_kinds(&log, "trace", 0, "needle", &kinds).unwrap();
        assert_eq!(first.total, PAGE_SIZE + 7);
        assert_eq!(first.events.len(), PAGE_SIZE);
        assert!(first.has_more);
        assert!(first
            .events
            .iter()
            .all(|event| matches!(event.kind, TraceKind::User | TraceKind::Assistant)));

        let second = project_kinds(&log, "trace", PAGE_SIZE, "needle", &kinds).unwrap();
        assert_eq!(second.total, PAGE_SIZE + 7);
        assert_eq!(second.events.len(), 7);
        assert!(!second.has_more);
        assert!(second.events.iter().all(|event| matches!(
            event.kind,
            TraceKind::User | TraceKind::Assistant
        )));
        // 两页拼起来是全部命中的 user + assistant，且无重复。
        let mut indexes: Vec<usize> = first
            .events
            .iter()
            .chain(second.events.iter())
            .map(|event| event.index)
            .collect();
        let count = indexes.len();
        indexes.sort_unstable();
        indexes.dedup();
        assert_eq!(indexes.len(), count);

        // 空类型数组 = 全部类型，但仍与关键词 AND。
        let all = project_kinds(&log, "trace", 0, "needle", &[]).unwrap();
        assert_eq!(all.total, PAGE_SIZE + 7);
        let no_keyword = project_kinds(&log, "trace", 0, "", &kinds).unwrap();
        assert_eq!(
            no_keyword.total,
            PAGE_SIZE + 3 + 4 + 1 // 63 条 user + 4 条 assistant + 1 条不命中关键词的 user
        );
        // 单类型兼容：旧 kind 字符串走 project。
        let legacy = project(&log, "trace", 0, "needle", "assistant").unwrap();
        assert_eq!(legacy.total, 4);
        assert!(legacy.events.iter().all(|event| event.kind == TraceKind::Assistant));
        // 未知类型不命中任何事件。
        let unknown = project_kinds(&log, "trace", 0, "", &["bogus".to_string()]).unwrap();
        assert_eq!(unknown.total, 0);
        assert!(unknown.events.is_empty());
    }
}
