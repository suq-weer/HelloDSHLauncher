//! 模型提供商的跨实例共享。
//!
//! DSH 里模型提供商由 `llm-pi-ai` 插件行的 `providers` 配置承载，默认是空（休眠）。
//! 共享层面走一条 patch overlay：所有实例启动时都追加同一个文件，因此改一处即全实例生效。
//!
//! 代价：因为 overlay 在 profile 层之后应用，实例内 Web 界面的「模型设置」页会拒绝保存
//!（config-editor 明确拒绝被更高层覆盖的行）。模型统一在启动器里改。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// 共享 providers patch 的插件行 id。
const PROVIDERS_ENTRY_ID: &str = "llm-pi-ai";

/// 生成只含 providers 的 patch 文本。
pub fn render_patch(providers_yaml: &str) -> String {
    if providers_yaml.trim().is_empty() {
        return format!(
            "# 由启动器生成：共享的模型提供商。\n\
             # 空 providers 表示不覆盖各实例自己的设置。\n\
             - id: {PROVIDERS_ENTRY_ID}\n  config:\n    providers: {{}}\n"
        );
    }
    // providers_yaml 是 providers 键下的映射体。`providers:` 本身在 4 空格缩进，
    // 它的子键必须更深一层 —— 少了这一层，provider 名会和 providers 同级，
    // 结果 provider 配置被静默丢掉（回读拿到 Null）。
    let indented: String = providers_yaml
        .lines()
        .map(|line| if line.trim().is_empty() { String::new() } else { format!("      {line}") })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "# 由启动器生成：共享的模型提供商。改这里会同时影响所有实例。\n\
         - id: {PROVIDERS_ENTRY_ID}\n  config:\n    providers:\n{indented}\n"
    )
}

/// 写入共享 providers patch。
pub fn write_patch(path: &Path, providers_yaml: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&tmp, render_patch(providers_yaml))?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(())
}

/// 读出当前 providers 的 YAML 文本；文件不存在或为空返回空串。
pub fn read_providers(path: &Path) -> Result<String> {
    if !path.exists() {
        return Ok(String::new());
    }
    let text = fs::read_to_string(path).context("读取共享 providers 失败")?;
    let doc: serde_yaml::Value = match serde_yaml::from_str(&text) {
        Ok(value) => value,
        Err(_) => return Ok(String::new()),
    };
    let Some(items) = doc.as_sequence() else {
        return Ok(String::new());
    };
    for item in items {
        let Some(mapping) = item.as_mapping() else { continue };
        let id = mapping
            .get(serde_yaml::Value::String("id".into()))
            .and_then(|v| v.as_str());
        if id != Some(PROVIDERS_ENTRY_ID) {
            continue;
        }
        let Some(providers) = mapping
            .get(serde_yaml::Value::String("config".into()))
            .and_then(|config| config.get("providers"))
        else {
            continue;
        };
        if providers.is_mapping() && providers.as_mapping().is_some_and(|m| m.is_empty()) {
            return Ok(String::new());
        }
        let rendered = serde_yaml::to_string(providers)?;
        return Ok(rendered.trim_start_matches("---\n").to_string());
    }
    Ok(String::new())
}

/// 校验一段 providers YAML 能否解析成映射。
pub fn validate_providers(providers_yaml: &str) -> Result<()> {
    if providers_yaml.trim().is_empty() {
        return Ok(());
    }
    let value: serde_yaml::Value = serde_yaml::from_str(providers_yaml).context("providers 不是合法 YAML")?;
    if !value.is_mapping() {
        anyhow::bail!("providers 必须是一个映射（provider 名为键）");
    }
    Ok(())
}

// ── 结构化读写：给 UI 用 ────────────────────────────────────────────────────
//
// 原版 dsh 的模型页把「有哪些 route」「用户配了什么」「密钥在不在」拆成三个来源。
// 启动器只有一个共享 providers 文件，所以这里把三者摊平成「一个提供商一条记录」，
// 供界面直接渲染。字段名跟 dsh 的 PiAiProviderProfile 对齐，避免来回翻译。

/// 一个国家/一条提供商记录，UI 直接渲染这个。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEntry {
    /// providers 字典的键，同时也是推理请求里选的 route id。
    pub provider: String,
    /// 界面上显示的名字；空则回退到 provider。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// 接口地址。
    ///
    /// 序列化名必须是 `baseURL`（全大写 URL），不是 camelCase 默认推出的 `baseUrl`。
    /// dsh 的 pi-ai 读的就是 `baseURL`；写成 `baseUrl` 时 dsh 认不出这个键，
    /// 请求就没有端点。serde 的 camelCase 规则把 `base_url` 转成 `baseUrl`，
    /// 所以这里显式改名，不靠默认规则。
    #[serde(rename = "baseURL")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// 协议：openai-completions / openai-responses / anthropic-messages / google-generative-ai。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    /// 凭证引用名（环境变量风格）。密钥存在凭据文件的 refs 下。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// 该 route 下的模型列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ProviderModel>,
    /// 其余未建模字段原样保留，避免界面保存一次就把用户的额外配置抹掉。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, serde_yaml::Value>,
}

/// 一个模型条目。字段按 dsh 的 PiAiModelProfile 取名。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    /// 输入模态，如 ["text", "image"]。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input: Vec<String>,
    /// 其余字段（如 reasoningEfforts）原样保留。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, serde_yaml::Value>,
}

/// 把 providers 映射拆成条目列表，按 provider 名排序。
pub fn parse_entries(providers_yaml: &str) -> Result<Vec<ProviderEntry>> {
    if providers_yaml.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_yaml::Value = serde_yaml::from_str(providers_yaml)
        .context("providers 不是合法 YAML")?;
    let Some(mapping) = value.as_mapping() else {
        anyhow::bail!("providers 必须是一个映射（provider 名为键）");
    };

    let mut entries = Vec::new();
    for (key, profile) in mapping {
        let Some(provider) = key.as_str() else { continue };
        let mut entry = ProviderEntry {
            provider: provider.to_string(),
            display_name: None,
            base_url: None,
            api: None,
            api_key_env: None,
            models: Vec::new(),
            extra: Default::default(),
        };

        if let Some(fields) = profile.as_mapping() {
            for (field_key, field_value) in fields {
                let Some(field) = field_key.as_str() else { continue };
                match field {
                    "displayName" => entry.display_name = as_string(field_value),
                    // dsh 只认 `baseURL`。`baseUrl` 是 camelCase 的默认写法，
                    // 历史上可能已经写进文件里；两种都读进来，写出时统一成
                    // `baseURL`，否则 dsh 读不到端点。
                    "baseURL" | "baseUrl" => entry.base_url = as_string(field_value),
                    "api" => entry.api = as_string(field_value),
                    "apiKeyEnv" => entry.api_key_env = as_string(field_value),
                    "models" => entry.models = parse_models(field_value),
                    other => {
                        entry.extra.insert(other.to_string(), field_value.clone());
                    }
                }
            }
        }
        entries.push(entry);
    }

    entries.sort_by(|a, b| a.provider.cmp(&b.provider));
    Ok(entries)
}

fn as_string(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::String(text) => Some(text.clone()),
        serde_yaml::Value::Number(number) => Some(number.to_string()),
        serde_yaml::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn parse_models(value: &serde_yaml::Value) -> Vec<ProviderModel> {
    let Some(items) = value.as_sequence() else { return Vec::new() };
    let mut models = Vec::new();
    for item in items {
        let Some(fields) = item.as_mapping() else { continue };
        let mut model = ProviderModel::default();
        for (key, field_value) in fields {
            let Some(field) = key.as_str() else { continue };
            match field {
                "id" => model.id = as_string(field_value).unwrap_or_default(),
                "name" => model.name = as_string(field_value),
                "contextWindow" => model.context_window = field_value.as_u64(),
                "maxTokens" => model.max_tokens = field_value.as_u64(),
                "input" => {
                    if let Some(list) = field_value.as_sequence() {
                        model.input = list.iter().filter_map(as_string).collect();
                    }
                }
                other => {
                    model.extra.insert(other.to_string(), field_value.clone());
                }
            }
        }
        if !model.id.is_empty() {
            models.push(model);
        }
    }
    models
}

/// 把条目列表写回 providers YAML 文本。
pub fn render_entries(entries: &[ProviderEntry]) -> Result<String> {
    if entries.is_empty() {
        return Ok(String::new());
    }
    let mut mapping = serde_yaml::Mapping::new();
    for entry in entries {
        if entry.provider.trim().is_empty() {
            anyhow::bail!("provider 名不能为空");
        }
        let mut fields = serde_yaml::Mapping::new();
        let mut put = |key: &str, value: serde_yaml::Value| {
            fields.insert(serde_yaml::Value::String(key.to_string()), value);
        };
        if let Some(name) = &entry.display_name {
            if !name.trim().is_empty() {
                put("displayName", serde_yaml::Value::String(name.clone()));
            }
        }
        if let Some(url) = &entry.base_url {
            if !url.trim().is_empty() {
                put("baseURL", serde_yaml::Value::String(url.clone()));
            }
        }
        if let Some(api) = &entry.api {
            if !api.trim().is_empty() {
                put("api", serde_yaml::Value::String(api.clone()));
            }
        }
        if let Some(reference) = &entry.api_key_env {
            if !reference.trim().is_empty() {
                put("apiKeyEnv", serde_yaml::Value::String(reference.clone()));
            }
        }
        if !entry.models.is_empty() {
            let models: Vec<serde_yaml::Value> = entry
                .models
                .iter()
                .map(|model| {
                    let mut item = serde_yaml::Mapping::new();
                    item.insert(
                        serde_yaml::Value::String("id".into()),
                        serde_yaml::Value::String(model.id.clone()),
                    );
                    if let Some(name) = &model.name {
                        item.insert(
                            serde_yaml::Value::String("name".into()),
                            serde_yaml::Value::String(name.clone()),
                        );
                    }
                    if let Some(window) = model.context_window {
                        item.insert(
                            serde_yaml::Value::String("contextWindow".into()),
                            serde_yaml::Value::Number(window.into()),
                        );
                    }
                    if let Some(max) = model.max_tokens {
                        item.insert(
                            serde_yaml::Value::String("maxTokens".into()),
                            serde_yaml::Value::Number(max.into()),
                        );
                    }
                    if !model.input.is_empty() {
                        let inputs: Vec<serde_yaml::Value> = model
                            .input
                            .iter()
                            .map(|value| serde_yaml::Value::String(value.clone()))
                            .collect();
                        item.insert(
                            serde_yaml::Value::String("input".into()),
                            serde_yaml::Value::Sequence(inputs),
                        );
                    }
                    for (key, value) in &model.extra {
                        item.insert(serde_yaml::Value::String(key.clone()), value.clone());
                    }
                    serde_yaml::Value::Mapping(item)
                })
                .collect();
            put("models", serde_yaml::Value::Sequence(models));
        }
        // 未建模字段原样带回，避免界面保存一次就抹掉高级配置。
        for (key, value) in &entry.extra {
            put(key, value.clone());
        }
        mapping.insert(
            serde_yaml::Value::String(entry.provider.clone()),
            serde_yaml::Value::Mapping(fields),
        );
    }
    let rendered = serde_yaml::to_string(&mapping)?;
    Ok(rendered.trim_start_matches("---\n").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_patch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dshl-prov-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("providers.patch.yml")
    }

    #[test]
    fn empty_providers_render_empty_mapping() {
        let text = render_patch("");
        // 必须是合法 YAML 序列，且 providers 是空映射
        let value: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let items = value.as_sequence().unwrap();
        assert_eq!(items.len(), 1);
        let mapping = items[0].as_mapping().unwrap();
        assert_eq!(
            mapping.get(serde_yaml::Value::String("id".into())).and_then(|v| v.as_str()),
            Some("llm-pi-ai")
        );
    }

    #[test]
    fn providers_round_trip() {
        let path = temp_patch();
        let input = "my-provider:\n  baseUrl: https://api.example.com/v1\n  apiKeyEnv: MY_KEY\n";
        write_patch(&path, input).unwrap();
        // 写出的 patch 必须能被读回同样的 providers
        let read_back = read_providers(&path).unwrap();
        let original: serde_yaml::Value = serde_yaml::from_str(input).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&read_back).unwrap();
        assert_eq!(original, parsed, "providers 回读后必须一致");
    }

    #[test]
    fn empty_file_reads_as_empty() {
        let path = temp_patch();
        write_patch(&path, "").unwrap();
        assert_eq!(read_providers(&path).unwrap(), "");
    }

    #[test]
    fn missing_file_reads_as_empty() {
        let path = temp_patch();
        assert!(!path.exists());
        assert_eq!(read_providers(&path).unwrap(), "");
    }

    #[test]
    fn parses_provider_entries() {
        let yaml = "my-provider:\n  displayName: 我的提供商\n  baseURL: https://api.example.com/v1\n  api: openai-completions\n  apiKeyEnv: MY_KEY\n  models:\n    - id: gpt-x\n      name: GPT-X\n      contextWindow: 128000\n      maxTokens: 8192\n      input: [text, image]\n";
        let entries = parse_entries(yaml).unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.provider, "my-provider");
        assert_eq!(entry.display_name.as_deref(), Some("我的提供商"));
        assert_eq!(entry.base_url.as_deref(), Some("https://api.example.com/v1"));
        assert_eq!(entry.api.as_deref(), Some("openai-completions"));
        assert_eq!(entry.api_key_env.as_deref(), Some("MY_KEY"));
        assert_eq!(entry.models.len(), 1);
        assert_eq!(entry.models[0].id, "gpt-x");
        assert_eq!(entry.models[0].context_window, Some(128000));
        assert_eq!(entry.models[0].input, vec!["text", "image"]);
    }

    /// 界面只建模了一部分字段；往返一次不能把没建模的字段丢掉。
    #[test]
    fn round_trip_preserves_unmodelled_fields() {
        let yaml = "route-a:\n  baseURL: https://a.example.com\n  apiKeyEnv: A_KEY\n  reasoning: high\n  retryPolicy:\n    maxRetries: 3\n  models:\n    - id: m1\n      reasoningEfforts:\n        low: low\n";
        let entries = parse_entries(yaml).unwrap();
        let rendered = render_entries(&entries).unwrap();
        let original: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
        let back: serde_yaml::Value = serde_yaml::from_str(&rendered).unwrap();
        assert_eq!(original, back, "未建模字段必须原样保留");
    }

    #[test]
    fn empty_entries_render_empty() {
        assert_eq!(render_entries(&[]).unwrap(), "");
        assert!(parse_entries("").unwrap().is_empty());
    }

    #[test]
    fn rejects_blank_provider_name() {
        let entry = ProviderEntry {
            provider: "   ".into(),
            display_name: None,
            base_url: None,
            api: None,
            api_key_env: None,
            models: vec![],
            extra: Default::default(),
        };
        assert!(render_entries(&[entry]).is_err());
    }

    #[test]
    fn invalid_yaml_is_rejected() {
        assert!(validate_providers("not: [unclosed").is_err());
        // 顶层不是映射也要拒
        assert!(validate_providers("- a\n- b").is_err());
        assert!(validate_providers("key: value").is_ok());
    }

    /// 接口地址的键名必须是 `baseURL`。
    ///
    /// serde 的 camelCase 默认会把 `base_url` 转成 `baseUrl`；前端送的是 `baseURL`，
    /// 名字对不上时 serde 静默丢弃该字段，保存后的 providers 里就没有地址，
    /// dsh 实例请求时拿不到端点。这条测试守住字段名不被改回默认规则。
    #[test]
    fn provider_entry_serializes_base_url_as_base_url() {
        let entry = ProviderEntry {
            provider: "my-provider".into(),
            display_name: None,
            base_url: Some("https://api.example.com/v1".into()),
            api: Some("openai-completions".into()),
            api_key_env: None,
            models: vec![],
            extra: Default::default(),
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            json.get("baseURL").and_then(|v| v.as_str()),
            Some("https://api.example.com/v1"),
            "序列化名必须是 baseURL"
        );
        assert!(
            json.get("baseUrl").is_none(),
            "不能同时出现 camelCase 的 baseUrl"
        );
    }

    /// 前端送来的 `baseURL` 必须能被反序列化回 base_url，不能被静默丢掉。
    #[test]
    fn provider_entry_deserializes_base_url_from_frontend() {
        let entry: ProviderEntry = serde_json::from_str(
            r#"{"provider":"my-provider","baseURL":"https://api.example.com/v1"}"#,
        )
        .unwrap();
        assert_eq!(entry.base_url.as_deref(), Some("https://api.example.com/v1"));
    }

    /// 端点地址必须真的落到写出的 YAML 里，否则 dsh 读不到。
    #[test]
    fn rendered_entries_keep_base_url() {
        let entry = ProviderEntry {
            provider: "my-provider".into(),
            display_name: None,
            base_url: Some("https://api.example.com/v1".into()),
            api: Some("openai-completions".into()),
            api_key_env: None,
            models: vec![],
            extra: Default::default(),
        };
        let yaml = render_entries(&[entry]).unwrap();
        assert!(yaml.contains("baseURL: https://api.example.com/v1"), "{yaml}");
        // 回读一次，地址不能丢
        let entries = parse_entries(&yaml).unwrap();
        assert_eq!(
            entries[0].base_url.as_deref(),
            Some("https://api.example.com/v1")
        );
    }

    /// 历史上写进文件的 `baseUrl`（小写 u）要能被读进来，并在写出时归一为 `baseURL`。
    #[test]
    fn legacy_base_url_spelling_is_normalised() {
        let yaml = "my-provider:\n  baseUrl: https://api.example.com/v1\n";
        let entries = parse_entries(yaml).unwrap();
        assert_eq!(
            entries[0].base_url.as_deref(),
            Some("https://api.example.com/v1"),
            "小写 u 的写法也要读得到"
        );
        let rendered = render_entries(&entries).unwrap();
        assert!(rendered.contains("baseURL:"), "{rendered}");
        assert!(!rendered.contains("baseUrl:"), "{rendered}");
        // 归一后不能同时留两份地址
        assert_eq!(rendered.matches("baseURL").count(), 1, "{rendered}");
    }

    /// 走完整写入路径：前端 JSON → ProviderEntry → patch 文件 → 回读。
    ///
    /// 用临时目录，不碰用户真实数据。守住「前端填的地址真的落到 dsh 读的那个文件里」。
    #[test]
    fn frontend_json_reaches_patch_file_with_base_url() {
        let dir = std::env::temp_dir().join(format!("dshl-prov-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("providers.patch.yml");

        // 前端实际送来的 JSON 形状（ModelsPage.vue 的 doSave 组装的 entry）
        let frontend_json = r#"{
            "provider": "my-gateway",
            "displayName": "我的网关",
            "baseURL": "https://gateway.example.com/v1",
            "api": "openai-completions",
            "apiKeyEnv": "MY_GATEWAY_API_KEY",
            "models": [{"id": "my-model", "name": "My Model"}]
        }"#;

        // 1. 前端 → 主进程：反序列化
        let entry: ProviderEntry = serde_json::from_str(frontend_json).unwrap();
        assert_eq!(entry.base_url.as_deref(), Some("https://gateway.example.com/v1"));

        // 2. 主进程 → YAML 文本
        let yaml = render_entries(&[entry]).unwrap();

        // 3. 写进 patch 文件
        write_patch(&path, &yaml).unwrap();

        // 4. 读回 patch，取出 providers 映射
        let read_back = read_providers(&path).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&read_back).unwrap();
        let profile = parsed.get("my-gateway").expect("my-gateway 必须存在");
        assert_eq!(
            profile.get("baseURL").and_then(|v| v.as_str()),
            Some("https://gateway.example.com/v1"),
            "YAML 里必须有 baseURL，dsh 才拿得到端点"
        );
        assert!(
            profile.get("baseUrl").is_none(),
            "不能是 baseUrl：dsh 的 pi-ai 只认 baseURL"
        );

        // 5. patch 文件本身也是对的（dsh 真正读的就是这个文件）
        let patch_text = std::fs::read_to_string(&path).unwrap();
        assert!(patch_text.contains("baseURL: https://gateway.example.com/v1"), "{patch_text}");

        std::fs::remove_dir_all(&dir).ok();
    }
}
