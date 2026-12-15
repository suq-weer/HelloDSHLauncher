//! 内置的模型规格表。
//!
//! 很多提供商的模型列表接口只返回 id 和名称，不返回上下文窗口与最大输出
//! （实测 TeleAI MaaS 就是如此）。这里按模型 id 兜底填一份已知规格，
//! 免得用户逐个手查。
//!
//! 匹配顺序：精确匹配 → 前缀匹配 → 关键词匹配。越靠前的规则越具体，
//! 所以带版本号的规则要放在同族的通用规则之前。
//!
//! 数值单位是 token。1K = 1024，1M = 1024 × 1024，与 dsh 的默认值口径一致
//! （DEFAULT_CONTEXT_WINDOW = 1_000_000 取整，这里按 1M = 1048576 计）。

use crate::providers::ProviderModel;

const K: u64 = 1024;
const M: u64 = 1024 * 1024;

/// 一条规格规则。
struct Rule {
    /// 匹配用的模式。
    pattern: Match,
    context_window: u64,
    max_tokens: u64,
    /// 已知的输入模态；空表示未知，不覆盖。
    input: &'static [&'static str],
    /// 模型用途；None 表示对话模型。
    kind: Option<ModelKind>,
}

/// 模型用途。目前只需要区分「不是对话模型」的那些。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// 视频生成。
    Video,
    /// 向量嵌入。
    Embedding,
    /// 语音。
    Audio,
    /// 图像生成。
    Image,
}

impl ModelKind {
    /// 中文标签，直接给界面用。
    pub fn label(self) -> &'static str {
        match self {
            ModelKind::Video => "视频模型",
            ModelKind::Embedding => "向量模型",
            ModelKind::Audio => "语音模型",
            ModelKind::Image => "图像模型",
        }
    }

    /// 能否作为对话模型在 dsh 里使用。
    pub fn is_chat(self) -> bool {
        false
    }
}

/// id 的匹配方式。
enum Match {
    /// 完全相等（不区分大小写）。
    Exact(&'static str),
    /// 以该串开头（不区分大小写）。
    Prefix(&'static str),
    /// 包含该串（不区分大小写）。
    Contains(&'static str),
}

/// 规格表。顺序有意义：具体规则在前，通用规则在后。
static RULES: &[Rule] = &[
    // ── DeepSeek ────────────────────────────────────────────────────────────
    // 带日期版本号的先列，输出更大（384K）。
    // 数值按 dsh 目录口径：V4.1-Flash 是 text+image / 1M / 256K。
    Rule {
        pattern: Match::Exact("deepseek-v4.1-flash-1017"),
        context_window: M,
        max_tokens: 256 * K,
        input: &["text", "image"],
        kind: None,
    },
    Rule {
        pattern: Match::Exact("deepseek-v4-pro-0813"),
        context_window: M,
        max_tokens: 384 * K,
        input: &["text"],
        kind: None,
    },
    Rule {
        pattern: Match::Contains("deepseek"),
        context_window: M,
        max_tokens: 128 * K,
        input: &["text"],
        kind: None,
    },
    // ── Hy4（腾讯混元）─────────────────────────────────────────────────────
    // 目录里 huggingface / opencode 口径都是 1M；fireworks 给 512K。
    // 取较通用的 1M，用户可按实际供应商覆盖。
    Rule {
        pattern: Match::Contains("hy4"),
        context_window: M,
        max_tokens: 64 * K,
        input: &["text", "image"],
        kind: None,
    },
    // ── MiniMax ─────────────────────────────────────────────────────────────
    Rule {
        pattern: Match::Contains("minimax"),
        context_window: M,
        max_tokens: 128 * K,
        input: &["text"],
        kind: None,
    },
    // ── 小米 MiMo ───────────────────────────────────────────────────────────
    Rule {
        pattern: Match::Contains("mimo"),
        context_window: M,
        max_tokens: 128 * K,
        input: &["text", "image"],
        kind: None,
    },
    // ── Space-Bunny ─────────────────────────────────────────────────────────
    Rule {
        pattern: Match::Contains("space-bunny"),
        context_window: M,
        max_tokens: 128 * K,
        input: &["text", "image"],
        kind: None,
    },
    // ── OpenAI GPT 系 ───────────────────────────────────────────────────────
    // 实际能力随订阅档位变化，这里取常见档位。
    Rule {
        pattern: Match::Prefix("gpt-"),
        context_window: 256 * K,
        max_tokens: 128 * K,
        input: &["text", "image"],
        kind: None,
    },
    Rule {
        pattern: Match::Prefix("o1"),
        context_window: 256 * K,
        max_tokens: 128 * K,
        input: &["text"],
        kind: None,
    },
    // ── 非对话模型：按用途标记 ──────────────────────────────────────────────
    Rule {
        pattern: Match::Contains("video"),
        context_window: 0,
        max_tokens: 0,
        input: &[],
        kind: Some(ModelKind::Video),
    },
    Rule {
        pattern: Match::Contains("embedding"),
        context_window: 0,
        max_tokens: 0,
        input: &[],
        kind: Some(ModelKind::Embedding),
    },
    Rule {
        pattern: Match::Contains("whisper"),
        context_window: 0,
        max_tokens: 0,
        input: &[],
        kind: Some(ModelKind::Audio),
    },
    Rule {
        pattern: Match::Contains("tts"),
        context_window: 0,
        max_tokens: 0,
        input: &[],
        kind: Some(ModelKind::Audio),
    },
    Rule {
        pattern: Match::Contains("dall-e"),
        context_window: 0,
        max_tokens: 0,
        input: &[],
        kind: Some(ModelKind::Image),
    },
];

/// 查一个模型 id 的规格。
fn lookup(model_id: &str) -> Option<&'static Rule> {
    let id = model_id.to_ascii_lowercase();
    RULES.iter().find(|rule| match &rule.pattern {
        Match::Exact(target) => id == target.to_ascii_lowercase(),
        Match::Prefix(target) => id.starts_with(&target.to_ascii_lowercase()),
        Match::Contains(target) => id.contains(&target.to_ascii_lowercase()),
    })
}

/// 用 dsh 自带的模型目录 + 内置规格表补全一个模型条目。
///
/// 查找顺序（前面的赢）：
/// 1. 接口已给的值 —— 不覆盖
/// 2. dsh 目录 —— 能对上时最准，但只是安装包发布时的快照
/// 3. 内置规格表 —— 兜新模型与聚合站别名
///
/// 只补空字段。同时标出模型用途（`kind` 走 `extra` 保留，不污染 ProviderModel 结构）。
pub fn enrich(model: &mut ProviderModel, catalog: Option<&crate::catalog::Catalog>) {
    // 先从 dsh 目录补（优先级高于内置表）。
    if let Some(found) = catalog.and_then(|catalog| catalog.find(&model.id)) {
        if model.context_window.is_none() {
            model.context_window = found.context_window;
        }
        if model.max_tokens.is_none() {
            model.max_tokens = found.max_tokens;
        }
        if model.input.is_empty() && !found.input.is_empty() {
            model.input = found.input.clone();
        }
    }

    let Some(rule) = lookup(&model.id) else { return };

    if model.context_window.is_none() && rule.context_window > 0 {
        model.context_window = Some(rule.context_window);
    }
    if model.max_tokens.is_none() && rule.max_tokens > 0 {
        model.max_tokens = Some(rule.max_tokens);
    }
    if model.input.is_empty() && !rule.input.is_empty() {
        model.input = rule.input.iter().map(|value| (*value).to_string()).collect();
    }
    if let Some(kind) = rule.kind {
        // 非对话模型的容量没有意义，清掉避免误导。
        model.context_window = None;
        model.max_tokens = None;
        model.extra.insert(
            "kind".to_string(),
            serde_yaml::Value::String(
                match kind {
                    ModelKind::Video => "video",
                    ModelKind::Embedding => "embedding",
                    ModelKind::Audio => "audio",
                    ModelKind::Image => "image",
                }
                .to_string(),
            ),
        );
    }
}

/// 判断一个模型是不是非对话模型（视频/向量/语音/图像）。
pub fn non_chat_kind(model: &ProviderModel) -> Option<ModelKind> {
    lookup(&model.id).and_then(|rule| rule.kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> ProviderModel {
        ProviderModel {
            id: id.to_string(),
            name: None,
            context_window: None,
            max_tokens: None,
            input: Vec::new(),
            extra: Default::default(),
        }
    }

    /// 数值按 dsh 目录口径：V4.1-Flash 是 text+image / 1M / 256K。
    #[test]
    fn fills_deepseek_v41_flash_from_table() {
        let mut m = model("DeepSeek-V4.1-Flash-1017");
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(M));
        assert_eq!(m.max_tokens, Some(256 * K));
        assert_eq!(m.input, vec!["text", "image"]);
    }

    /// V4-Pro 的输出上限是 384K（目录口径）。
    #[test]
    fn fills_deepseek_v4_pro_with_384k_output() {
        let mut m = model("DeepSeek-V4-Pro-0813");
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(M));
        assert_eq!(m.max_tokens, Some(384 * K));
    }

    #[test]
    fn fills_plain_deepseek_with_128k_output() {
        let mut m = model("deepseek-v4");
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(M));
        assert_eq!(m.max_tokens, Some(128 * K));
    }

    /// hy4 按目录里较通用的 1M 口径。
    #[test]
    fn fills_hy4_with_1m() {
        let mut m = model("Hy4 flash");
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(M));
        assert_eq!(m.max_tokens, Some(64 * K));
    }

    #[test]
    fn fills_gpt_with_256k() {
        let mut m = model("gpt-5");
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(256 * K));
        assert_eq!(m.max_tokens, Some(128 * K));
    }

    /// 接口给了值就以接口为准，本地表不能覆盖。
    #[test]
    fn does_not_override_endpoint_values() {
        let mut m = model("deepseek-v4");
        m.context_window = Some(12345);
        m.max_tokens = Some(678);
        enrich(&mut m, None);
        assert_eq!(m.context_window, Some(12345));
        assert_eq!(m.max_tokens, Some(678));
    }

    /// 视频模型要打标签，且不填容量。
    #[test]
    fn marks_video_models() {
        let mut m = model("Xing-Video2.1");
        enrich(&mut m, None);
        assert_eq!(non_chat_kind(&m), Some(ModelKind::Video));
        assert_eq!(m.context_window, None);
        assert_eq!(m.max_tokens, None);
    }

    #[test]
    fn recognises_embedding_models() {
        let mut m = model("text-embedding-004");
        enrich(&mut m, None);
        assert_eq!(non_chat_kind(&m), Some(ModelKind::Embedding));
    }

    #[test]
    fn chat_models_have_no_kind() {
        let m = model("xing4.0-29b-a4b");
        assert_eq!(non_chat_kind(&m), None);
    }

    #[test]
    fn unknown_models_are_left_alone() {
        let mut m = model("totally-unknown-model");
        enrich(&mut m, None);
        assert_eq!(m.context_window, None);
        assert_eq!(m.max_tokens, None);
    }
}
