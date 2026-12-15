//! 从提供商的接口拉取模型列表。
//!
//! 照 dsh 的 `discoverModels` 实现（packages/llm/llm-pi-ai/src/discovery.ts:323）：
//! 对 `{baseURL}/models` 发一次 GET，按协议解析响应。
//!
//! 各协议的列举地址与请求头不一样：
//! - openai-completions / openai-responses → `{base}/models`，`Authorization: Bearer <key>`
//! - anthropic-messages → `{root}/v1/models?limit=1000`，`x-api-key` + `anthropic-version`
//!   其中 root 是去掉尾部 `/v1` 的 base（网关两种写法都发）
//! - google-generative-ai → `{base}/models?pageSize=1000`，`x-goog-api-key`
//!
//! 响应形状也不一样：OpenAI 系读 `data[]`（或 `models{}`），Gemini 读 `models[]`
//! 并跳过不能 `generateContent` 的条目（比如 embedding 模型）。

use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::time::Duration;

use crate::providers::ProviderModel;

/// Anthropic 列举接口要求的固定版本号。
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// 一次列举请求的最大条数（不跟分页）。
const MODEL_LIMIT: u32 = 1000;
/// 响应体上限，防止异常接口灌爆内存。
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// 探测超时。模型列举是同步交互，等太久不如直接报错让用户重试。
const TIMEOUT: Duration = Duration::from_secs(30);

/// 一次探测的结果。
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryResult {
    /// 拉到的模型，按接口返回顺序。
    pub models: Vec<ProviderModel>,
    /// 实际请求的地址，便于用户核对。
    pub url: String,
    /// 其中有多少个的容量是靠内置规格表补的（接口没给）。
    pub filled_from_table: usize,
    /// 其中有多少个不是对话模型（视频/向量/语音/图像）。
    pub non_chat_count: usize,
}

/// 该协议是否支持列举模型。
pub fn is_listable(api: &str) -> bool {
    matches!(
        api,
        "openai-completions" | "openai-responses" | "anthropic-messages" | "google-generative-ai"
    )
}

/// 按协议拼出列举地址。
///
/// 与 dsh 的 `listingUrl` 一致：把 baseURL 当作前缀拼接，而不是当作 URL 去 resolve，
/// 这样带路径的网关地址（如 `https://gw.example/openai/v1`）不会丢掉中间段。
pub fn listing_url(base_url: &str, api: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    match api {
        "google-generative-ai" => format!("{base}/models?pageSize={MODEL_LIMIT}"),
        "anthropic-messages" => {
            // 网关两种写法都有：去掉一个尾部 /v1 再补 /v1/models。
            let root = base.strip_suffix("/v1").unwrap_or(base);
            format!("{root}/v1/models?limit={MODEL_LIMIT}")
        }
        _ => format!("{base}/models"),
    }
}

/// 拉取模型列表。`api_key` 为空时不带认证头（部分自建网关免认证）。
pub async fn discover(
    base_url: &str,
    api: &str,
    api_key: Option<&str>,
) -> Result<DiscoveryResult> {
    if base_url.trim().is_empty() {
        bail!("请先填写 Base URL，否则无法获取模型列表");
    }
    if !is_listable(api) {
        bail!("协议 {api} 不支持自动获取模型列表，请手工添加");
    }

    let url = listing_url(base_url, api);
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("HelloDSHLauncher")
        .build()
        .map_err(|error| anyhow!("创建 HTTP 客户端失败：{error}"))?;

    let mut request = client
        .get(&url)
        .header("accept", "application/json");
    if let Some(key) = api_key.map(str::trim).filter(|value| !value.is_empty()) {
        request = match api {
            "anthropic-messages" => request
                .header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_VERSION),
            "google-generative-ai" => request.header("x-goog-api-key", key),
            _ => request.header("authorization", format!("Bearer {key}")),
        };
    }

    tracing::info!(%url, %api, has_key = api_key.is_some(), "拉取模型列表");
    let response = request
        .send()
        .await
        .map_err(|error| anyhow!("无法连接 {url}：{error}"))?;

    let status = response.status();
    if !status.is_success() {
        let hint = match status.as_u16() {
            401 | 403 => "；请检查 API 密钥",
            404 => "；该地址可能不是 OpenAI 兼容接口，或缺少 /v1",
            _ => "",
        };
        bail!("{url} 返回 {status}{hint}");
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|error| anyhow!("读取响应失败：{error}"))?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        bail!("响应超过 {} MB，拒绝解析", MAX_RESPONSE_BYTES / 1024 / 1024);
    }
    let text = String::from_utf8_lossy(&bytes);
    let body: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| anyhow!("{url} 没有返回 JSON：{error}"))?;

    let models = if api == "google-generative-ai" {
        parse_gemini(&body).map_err(|error| anyhow!("{url}：{error}"))?
    } else {
        parse_openai_like(&body).map_err(|error| anyhow!("{url}：{error}"))?
    };

    if models.is_empty() {
        bail!("{url} 返回了空列表；可能需要密钥，或该接口不提供模型列举");
    }

    // 接口通常不返回容量；用内置规格表兜底补全。
    // 只补空字段——接口给了值就以接口为准。
    let mut models = models;
    // 加载 dsh 自带的模型目录（比内置表准，但只是发布时的快照）。
    let catalog = crate::catalog::locate_data_dir()
        .map(|dir| crate::catalog::Catalog::load(&dir))
        .transpose()
        .ok()
        .flatten();
    if let Some(catalog) = &catalog {
        tracing::debug!(entries = catalog.len(), "dsh 模型目录已加载");
    }
    for model in &mut models {
        crate::model_specs::enrich(model, catalog.as_ref());
    }
    let filled = models.iter().filter(|m| m.context_window.is_some()).count();
    let non_chat = models
        .iter()
        .filter(|m| crate::model_specs::non_chat_kind(m).is_some())
        .count();
    tracing::info!(
        count = models.len(),
        filled,
        non_chat,
        "模型列表已获取"
    );
    Ok(DiscoveryResult {
        models,
        url,
        filled_from_table: filled,
        non_chat_count: non_chat,
    })
}

/// OpenAI 系的响应：`data[]` 或 `models{}`。
fn parse_openai_like(body: &serde_json::Value) -> Result<Vec<ProviderModel>, String> {
    let raw_entries: Vec<&serde_json::Value> = if let Some(data) = body.get("data").and_then(|v| v.as_array()) {
        data.iter().collect()
    } else if let Some(models) = body.get("models").and_then(|v| v.as_object()) {
        models.values().filter(|value| value.is_object()).collect()
    } else {
        return Err("响应既没有 data 数组也没有 models 对象；请手工添加模型".into());
    };

    let mut models = Vec::new();
    for entry in raw_entries {
        let Some(id) = label(entry.get("id")) else { continue };
        let name = label(entry.get("name"))
            .or_else(|| label(entry.get("display_name")))
            .or_else(|| label(entry.get("displayName")))
            .unwrap_or_else(|| id.clone());
        let context_window = capacity(&[
            entry.get("contextWindow"),
            entry.get("context_window"),
            entry.get("context_length"),
            entry.get("max_input_tokens"),
            entry.pointer("/limit/context"),
        ]);
        let max_tokens = capacity(&[
            entry.get("maxOutputTokens"),
            entry.get("max_output_tokens"),
            entry.get("maxTokens"),
            entry.get("max_tokens"),
            entry.pointer("/limit/output"),
            entry.pointer("/top_provider/max_completion_tokens"),
        ]);
        models.push(ProviderModel {
            id,
            name: Some(name),
            context_window,
            max_tokens,
            input: Vec::new(),
            extra: Default::default(),
        });
    }
    Ok(models)
}

/// Gemini 的响应：`models[]`，跳过不能 generateContent 的条目。
fn parse_gemini(body: &serde_json::Value) -> Result<Vec<ProviderModel>, String> {
    let listed = body
        .get("models")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "响应没有 models 数组；请手工添加模型".to_string())?;

    let mut models = Vec::new();
    for entry in listed {
        // 声明了生成方法但不含 generateContent 的（如 embedding）不能用于对话。
        if let Some(methods) = entry.get("supportedGenerationMethods").and_then(|v| v.as_array()) {
            let supports = methods
                .iter()
                .any(|value| value.as_str() == Some("generateContent"));
            if !supports {
                continue;
            }
        }
        // name 形如 models/gemini-2.5-pro，去掉前缀才是请求用的 id。
        let Some(raw_name) = label(entry.get("name")) else { continue };
        let id = raw_name.strip_prefix("models/").unwrap_or(&raw_name).to_string();
        if id.is_empty() {
            continue;
        }
        let name = label(entry.get("displayName")).unwrap_or_else(|| id.clone());
        models.push(ProviderModel {
            id,
            name: Some(name),
            context_window: capacity(&[entry.get("inputTokenLimit")]),
            max_tokens: capacity(&[entry.get("outputTokenLimit")]),
            input: Vec::new(),
            extra: Default::default(),
        });
    }
    Ok(models)
}

fn label(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(|item| item.as_str())
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn capacity(candidates: &[Option<&serde_json::Value>]) -> Option<u64> {
    for candidate in candidates {
        if let Some(number) = candidate.and_then(|value| value.as_u64()) {
            if number > 0 {
                return Some(number);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_listing_urls_per_protocol() {
        assert_eq!(
            listing_url("https://api.example.com/v1", "openai-completions"),
            "https://api.example.com/v1/models"
        );
        // 尾部斜杠被吃掉
        assert_eq!(
            listing_url("https://api.example.com/v1/", "openai-responses"),
            "https://api.example.com/v1/models"
        );
        // Gemini 带 pageSize
        assert_eq!(
            listing_url("https://generativelanguage.googleapis.com/v1beta", "google-generative-ai"),
            "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000"
        );
        // Anthropic 去掉尾部 /v1 再补 /v1/models
        assert_eq!(
            listing_url("https://api.anthropic.com/v1", "anthropic-messages"),
            "https://api.anthropic.com/v1/models?limit=1000"
        );
        assert_eq!(
            listing_url("https://api.anthropic.com", "anthropic-messages"),
            "https://api.anthropic.com/v1/models?limit=1000"
        );
        // 带路径的网关不丢中间段
        assert_eq!(
            listing_url("https://gw.example/openai/v1", "openai-completions"),
            "https://gw.example/openai/v1/models"
        );
    }

    #[test]
    fn parses_openai_data_array() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"data":[
                {"id":"gpt-5","name":"GPT-5","context_length":128000,"max_output_tokens":8192},
                {"id":"gpt-5-mini","context_window":32000}
            ]}"#,
        )
        .unwrap();
        let models = parse_openai_like(&body).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gpt-5");
        assert_eq!(models[0].name.as_deref(), Some("GPT-5"));
        assert_eq!(models[0].context_window, Some(128000));
        assert_eq!(models[0].max_tokens, Some(8192));
        // 没有 name 时回退到 id
        assert_eq!(models[1].name.as_deref(), Some("gpt-5-mini"));
    }

    #[test]
    fn parses_openai_models_object() {
        let body: serde_json::Value =
            serde_json::from_str(r#"{"models":{"a":{"id":"model-a"},"b":{"id":"model-b"}}}"#).unwrap();
        let models = parse_openai_like(&body).unwrap();
        assert_eq!(models.len(), 2);
    }

    #[test]
    fn rejects_unrecognised_shape() {
        let body: serde_json::Value = serde_json::from_str(r#"{"error":"nope"}"#).unwrap();
        assert!(parse_openai_like(&body).is_err());
    }

    #[test]
    fn parses_gemini_and_skips_non_chat_models() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"models":[
                {"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro",
                 "inputTokenLimit":1048576,"outputTokenLimit":65536,
                 "supportedGenerationMethods":["generateContent"]},
                {"name":"models/text-embedding-004",
                 "supportedGenerationMethods":["embedContent"]}
            ]}"#,
        )
        .unwrap();
        let models = parse_gemini(&body).unwrap();
        assert_eq!(models.len(), 1, "embedding 模型应被跳过");
        // models/ 前缀被去掉
        assert_eq!(models[0].id, "gemini-2.5-pro");
        assert_eq!(models[0].name.as_deref(), Some("Gemini 2.5 Pro"));
        assert_eq!(models[0].context_window, Some(1048576));
    }

    #[test]
    fn listable_protocols() {
        assert!(is_listable("openai-completions"));
        assert!(is_listable("openai-responses"));
        assert!(is_listable("anthropic-messages"));
        assert!(is_listable("google-generative-ai"));
        assert!(!is_listable("unknown"));
    }
}
