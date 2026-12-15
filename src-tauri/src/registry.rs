//! 启动器注册表：版本表、实例表与全局设置，持久化于 `launcher.json`。

use std::fs;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::dirs;

/// 一个已安装的 dsh 版本。
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersion {
    /// 版本号，同时是 `versions/<ver>` 的目录名。
    pub version: String,
    /// 安装完成时间（UTC RFC3339）。
    pub installed_at: String,
    /// 安装后解析出的入口文件绝对路径。
    pub bin_path: String,
    /// 该版本声明的 Node 要求。
    #[serde(default)]
    pub node_requirement: Option<String>,
    /// 安装时是否放行了 npm 拦截的安装脚本。
    #[serde(default)]
    pub scripts_allowed: bool,
}

/// 实例的启动相关配置。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstanceConfig {
    /// 使用的 dsh 版本。
    #[serde(default)]
    pub version: String,
    /// 要启动的 profile 名。
    #[serde(default = "default_profile")]
    pub profile: String,
    /// Node 可执行文件；为空时用 PATH 上的 node。
    #[serde(default)]
    pub node_path: Option<String>,
    /// 是否启用 bwrap 整进程围栏。
    #[serde(default)]
    pub sandbox: bool,
    /// 额外启动参数，追加在 dsh 自己参数之后。
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// 是否覆盖共享的模型提供商（true 时该实例用自己的 providers）。
    #[serde(default)]
    pub own_providers: bool,
    /// 是否共享账号登录态。
    #[serde(default = "default_true")]
    pub share_credentials: bool,
}

/// 新建实例时前端提交的配置：布尔项可以是 `None`，表示「跟随全局设置的默认值」。
///
/// 直接用 `InstanceConfig` 无法区分「用户明确关掉」和「没填」，所以创建走这个类型；
/// 存储时再落成具体的 `InstanceConfig`。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDraft {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub node_path: Option<String>,
    /// `None` 表示跟随设置里的默认围栏开关。
    #[serde(default)]
    pub sandbox: Option<bool>,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(default)]
    pub own_providers: bool,
    /// `None` 表示跟随设置里的默认共享开关。
    #[serde(default)]
    pub share_credentials: Option<bool>,
}

impl InstanceDraft {
    /// 套用全局默认值，得到要持久化的配置。
    pub fn with_defaults(self, settings: &Settings) -> InstanceConfig {
        InstanceConfig {
            version: self.version,
            profile: if self.profile.trim().is_empty() {
                "web".to_string()
            } else {
                self.profile
            },
            node_path: self.node_path,
            sandbox: self.sandbox.unwrap_or(settings.default_sandbox),
            extra_args: self.extra_args,
            own_providers: self.own_providers,
            share_credentials: self
                .share_credentials
                .unwrap_or(settings.default_share_credentials),
        }
    }
}

fn default_profile() -> String {
    "web".to_string()
}

fn default_true() -> bool {
    true
}

/// 实例的完整信息，持久化于 `instances/<id>/instance.json`。
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    pub id: String,
    pub name: String,
    pub created_at: String,
    /// 相对数据根的实例目录，形如 `instances/<id>`。
    pub path: String,
    pub config: InstanceConfig,
}

/// 全局设置。
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// npm registry，默认官方源。
    #[serde(default = "default_registry")]
    pub registry: String,
    /// 全局 Node 路径覆盖。
    #[serde(default)]
    pub node_path: Option<String>,
    /// 新实例默认是否开围栏。
    #[serde(default)]
    pub default_sandbox: bool,
    /// 新实例默认是否共享登录态。
    #[serde(default = "default_true")]
    pub default_share_credentials: bool,
}

fn default_registry() -> String {
    "https://registry.npmjs.org/".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            registry: default_registry(),
            node_path: None,
            default_sandbox: false,
            default_share_credentials: true,
        }
    }
}

/// 落盘的注册表。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    #[serde(default)]
    pub versions: Vec<InstalledVersion>,
    #[serde(default)]
    pub instances: Vec<InstanceInfo>,
    #[serde(default)]
    pub settings: Settings,
}

/// 写入时先写临时文件再改名，读者只会看到完整的旧内容或新内容。
fn write_atomic(path: &std::path::Path, content: &str) -> Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(())
}

/// 读取注册表；文件不存在时返回默认值。
pub fn load() -> Result<Registry> {
    let path = dirs::registry_file()?;
    if !path.exists() {
        return Ok(Registry::default());
    }
    let data = fs::read_to_string(&path).context("读取 launcher.json 失败")?;
    if data.trim().is_empty() {
        return Ok(Registry::default());
    }
    serde_json::from_str(&data).context("解析 launcher.json 失败")
}

pub fn save(registry: &Registry) -> Result<()> {
    let path = dirs::registry_file()?;
    let data = serde_json::to_string_pretty(registry)?;
    write_atomic(&path, &data)
}

/// 把实例名清洗成安全的目录名；清洗后为空返回空串。
pub fn sanitize_id(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' | '\n' | '\r' | '\t'
            )
        })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        String::new()
    } else {
        cleaned
    }
}

/// 目录名是否可安全使用（挡路径穿越与空名）。
pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty() && !id.contains('/') && !id.contains('\\') && !id.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_falls_back_to_settings() {
        let settings = Settings {
            default_sandbox: true,
            default_share_credentials: false,
            ..Settings::default()
        };
        let draft = InstanceDraft {
            version: "0.2.3-alpha.4".into(),
            profile: "web".into(),
            sandbox: None,
            share_credentials: None,
            ..Default::default()
        };
        let config = draft.with_defaults(&settings);
        assert!(config.sandbox, "未指定时应跟随设置的默认围栏开关");
        assert!(!config.share_credentials, "未指定时应跟随设置的默认共享开关");
    }

    #[test]
    fn draft_overrides_settings_when_explicit() {
        let settings = Settings {
            default_sandbox: true,
            default_share_credentials: true,
            ..Settings::default()
        };
        let draft = InstanceDraft {
            version: "0.2.3-alpha.4".into(),
            profile: "headless".into(),
            sandbox: Some(false),
            share_credentials: Some(false),
            ..Default::default()
        };
        let config = draft.with_defaults(&settings);
        // 用户显式关掉就不能被设置的默认值盖回去
        assert!(!config.sandbox);
        assert!(!config.share_credentials);
        assert_eq!(config.profile, "headless");
    }

    #[test]
    fn empty_profile_falls_back_to_web() {
        let draft = InstanceDraft {
            version: "1".into(),
            profile: "   ".into(),
            ..Default::default()
        };
        assert_eq!(draft.with_defaults(&Settings::default()).profile, "web");
    }

    #[test]
    fn sanitize_rejects_unsafe_ids() {
        assert_eq!(sanitize_id(""), "");
        assert_eq!(sanitize_id(".."), "");
        assert_eq!(sanitize_id("  "), "");
        // 路径分隔符被剥掉
        assert_eq!(sanitize_id("a/b"), "ab");
        assert!(!is_safe_id("a/b"));
        assert!(!is_safe_id(".."));
        assert!(is_safe_id("normal-name"));
    }
}
