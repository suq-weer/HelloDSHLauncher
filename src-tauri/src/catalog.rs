//! 查 dsh 自带的模型目录（pi-ai catalog）。
//!
//! dsh 判断模型能力时用的就是这份数据，所以它比任何外部文档都贴近实际：
//! 每个模型条目带 `input`（输入模态）、`contextWindow`、`maxTokens`。
//!
//! 目录随 dsh 安装包一起发布，是**固定快照**——新发布的模型不在里面。
//! 所以它是三级兜底中的第二级：
//!
//! 1. 接口返回的值（最准，就是这家供应商的实际口径）
//! 2. 本目录（能对上时很准，但只有 dsh 发布时已知的模型）
//! 3. 内置规格表（`model_specs`，兜新模型与聚合站别名）
//!
//! 目录数据在 `<dsh>/node_modules/@earendil-works/pi-ai/dist/providers/data/*.json`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;

/// 一条目录记录。
#[derive(Debug, Clone)]
pub struct CatalogModel {
    /// 输入模态，如 ["text", "image"]。
    pub input: Vec<String>,
    pub context_window: Option<u64>,
    pub max_tokens: Option<u64>,
}

/// 目录索引：按归一化后的 id 与名称查。
#[derive(Debug, Default)]
pub struct Catalog {
    /// 归一化 id → 记录。同一 id 在多个 provider 下出现时取第一个。
    by_id: HashMap<String, CatalogModel>,
    /// 归一化名称 → 记录（名称常常比 id 更好认）。
    by_name: HashMap<String, CatalogModel>,
}

/// 归一化：去掉分隔符并转小写，让 `deepseek-ai/DeepSeek-V4.1-Flash-1017`
/// 能匹配上 `deepseekv4.1flash1017`。
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Catalog {
    /// 从数据目录加载。目录不存在时返回空索引（不报错——没装 dsh 也能用启动器）。
    pub fn load(data_dir: &Path) -> Result<Self> {
        let mut catalog = Catalog::default();
        let entries = match std::fs::read_dir(data_dir) {
            Ok(entries) => entries,
            Err(_) => return Ok(catalog),
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Ok(document) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            // 结构：{ "<api>": { "<key>": { id, name, input, contextWindow, maxTokens, ... } } }
            let Some(apis) = document.as_object() else { continue };
            for models in apis.values() {
                let Some(models) = models.as_object() else { continue };
                for (key, model) in models {
                    let Some(model) = model.as_object() else { continue };
                    let Some(input) = model.get("input").and_then(|value| value.as_array()) else {
                        continue;
                    };
                    let record = CatalogModel {
                        input: input
                            .iter()
                            .filter_map(|value| value.as_str().map(str::to_string))
                            .collect(),
                        context_window: model.get("contextWindow").and_then(|v| v.as_u64()),
                        max_tokens: model.get("maxTokens").and_then(|v| v.as_u64()),
                    };
                    let id = model
                        .get("id")
                        .and_then(|value| value.as_str())
                        .unwrap_or(key);
                    catalog
                        .by_id
                        .entry(normalize(id))
                        .or_insert_with(|| record.clone());
                    // 也登记不带 provider 前缀的尾段，方便用短名查。
                    if let Some(tail) = id.rsplit('/').next() {
                        catalog
                            .by_id
                            .entry(normalize(tail))
                            .or_insert_with(|| record.clone());
                    }
                    if let Some(name) = model.get("name").and_then(|value| value.as_str()) {
                        if !name.is_empty() {
                            catalog
                                .by_name
                                .entry(normalize(name))
                                .or_insert_with(|| record.clone());
                        }
                    }
                }
            }
        }
        Ok(catalog)
    }

    /// 按 id 或名称查一条记录。
    pub fn find(&self, model_id: &str) -> Option<&CatalogModel> {
        let key = normalize(model_id);
        self.by_id.get(&key).or_else(|| self.by_name.get(&key))
    }

    /// 记录条数，用于日志。
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// 在若干候选路径里找 pi-ai 的 providers/data 目录。
pub fn locate_data_dir() -> Option<PathBuf> {
    let suffix = "node_modules/@earendil-works/pi-ai/dist/providers/data";

    // 1) 启动器自己装的版本目录：<数据根>/versions/<ver>/
    if let Ok(versions) = crate::dirs::versions() {
        if let Ok(entries) = std::fs::read_dir(&versions) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path().join(suffix))
                .filter(|path| path.is_dir())
                .collect();
            // 版本目录名排序取最后一个（通常是最新装的）。
            candidates.sort();
            if let Some(found) = candidates.pop() {
                return Some(found);
            }
        }
    }

    // 2) 系统安装的 dsh 桌面版。
    let system = PathBuf::from("/opt/dsh-desktop-linux-bin/resources/app/dsh").join(suffix);
    if system.is_dir() {
        return Some(system);
    }

    // 3) 环境变量覆盖，便于测试。
    if let Ok(explicit) = std::env::var("DSHL_PI_AI_DIR") {
        let path = PathBuf::from(explicit);
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_separators_and_case() {
        assert_eq!(
            normalize("deepseek-ai/DeepSeek-V4.1-Flash-1017"),
            "deepseekaideepseekv41flash1017"
        );
        assert_eq!(normalize("Hy4 flash"), "hy4flash");
    }

    /// 目录不存在时应当安静地返回空索引，而不是让启动器起不来。
    #[test]
    fn missing_directory_yields_empty_catalog() {
        let catalog = Catalog::load(Path::new("/nonexistent/pi-ai")).unwrap();
        assert!(catalog.is_empty());
    }

    #[test]
    fn loads_real_catalog_when_present() {
        let Some(dir) = locate_data_dir() else {
            // 没装 dsh 的环境跳过
            return;
        };
        let catalog = Catalog::load(&dir).unwrap();
        assert!(!catalog.is_empty(), "真实目录不应为空");
        // deepseek 系一定在目录里
        let hit = catalog.find("deepseek-v4-pro");
        assert!(hit.is_some(), "deepseek-v4-pro 应当能查到");
        let hit = hit.unwrap();
        assert!(!hit.input.is_empty());
    }
}
