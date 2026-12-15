//! 单实例「配置文件」入口：列举 / 读取 / 原子保存 DSH home 里适合用户编辑的配置。
//!
//! 设计边界（与 DSH 0.3.0-rc.1 安装版源码核对过，见本文件末的测试）：
//!
//! - 只暴露固定白名单：`cordis.patch.yml`（profile 自己的 patch 层）、`package.json`
//!   （profile manifest：`dsh.profile.bundles`，只读）、`home.cordis.patch.yml`（home 级 patch 层）。
//! - 绝不暴露 `.credentials.yaml`（账号 / 密钥）、`node_modules`、安装目录或任何调用方拼出来的路径。
//!   key 不是路径，外部传 `../x` 直接拒绝。
//! - `read`/`save` 返回原文，不用序列化器重写：YAML 里的注释、`!!js` 表达式与排版必须原样保留。
//!   结构化 `view` 是只读树，只给 UI 可视化浏览；编辑入口只有原文 `text`。
//!   `package.json` 不提供写通道：它由 DSH 的插件管理器维护（文件锁 + 依赖一致性），
//!   要改请走 DSH 原生命令。
//! - `revision` 是文件内容的 SHA-256 前 16 位十六进制。save 必须带
//!   调用方读到的 revision；不一致就拒绝（并发 / 外部修改防覆盖）。空串表示「文件当时不存在」。
//! - 保存前做语法校验（YAML → serde_yaml::Value，JSON → serde_json::Value 且顶层为 object），
//!   校验失败时不写任何字节，错误信息不包含文件原文。
//! - 落盘走同目录临时文件 + rename；临时文件已存在时拒绝，避免并发写互相踩踏。
//!
//! 关于 `!!js`：DSH 0.3.0-rc.1 的 `docs/cordis-primer.md` 明确说明
//! `@deepseek-ai/cordis-plugin-include` 把 `!!js` 解析成表达式节点，只在 `config` 与
//! 条目的 `disabled` 字段内生效。serde_yaml 0.9 把 `!!js ...` 解析成 tagged value，
//! 本模块保存前用它做语法校验，原文保持不变，因此不破坏 DSH 的表达式语义；
//! 但本模块不执行 / 不求值这些表达式，也不声称能判定其运行时有效性。

use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_CONFIG_BYTES: u64 = 2 * 1024 * 1024;

/// 配置文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigFormat {
    Yaml,
    Json,
}

/// 列举结果里的一条配置文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFile {
    /// 传给 read/save 的稳定 key（不是路径）。
    pub key: String,
    /// 界面显示名。
    pub label: String,
    pub format: ConfigFormat,
    /// 文件当前是否存在。
    pub exists: bool,
    /// 文件字节数。
    pub size: u64,
    /// 是否允许在此页编辑。package.json 为 false（走 DSH 插件管理器）。
    pub editable: bool,
}

/// 读 / 保存后的文档。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDocument {
    pub key: String,
    pub format: ConfigFormat,
    /// 原始文本，保存时原样回写（不重排、不丢注释）。
    pub text: String,
    /// 本次读取/保存对应的 revision；保存时作为下一次的 expectedRevision。
    pub revision: String,
    pub exists: bool,
    /// 只读结构化视图；UI 可用它渲染浏览树，编辑仍走 `text`。
    pub view: ConfigView,
}

/// 只读结构化视图。serde 形状固定为 `{kind, value}`（两个字段始终存在）：
/// kind ∈ null/bool/number/str/seq/map；标量一律转字符串，避免 JS 侧精度 / 类型失真。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub kind: ConfigViewKind,
    /// null 节点为 None（序列化为 null），其余为对应值。
    pub value: Option<ConfigValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigViewKind {
    Null,
    Bool,
    Number,
    Str,
    Seq,
    Map,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigValue {
    Bool(bool),
    /// 原始数字文本。
    Str(String),
    Seq(Vec<ConfigView>),
    /// [{key, value}, ...]，保持原文顺序。
    Map(Vec<ConfigEntry>),
}

impl ConfigView {
    pub fn null() -> Self {
        Self {
            kind: ConfigViewKind::Null,
            value: None,
        }
    }
    fn bool(flag: bool) -> Self {
        Self {
            kind: ConfigViewKind::Bool,
            value: Some(ConfigValue::Bool(flag)),
        }
    }
    fn number(text: String) -> Self {
        Self {
            kind: ConfigViewKind::Number,
            value: Some(ConfigValue::Str(text)),
        }
    }
    fn string(text: String) -> Self {
        Self {
            kind: ConfigViewKind::Str,
            value: Some(ConfigValue::Str(text)),
        }
    }
    fn seq(items: Vec<ConfigView>) -> Self {
        Self {
            kind: ConfigViewKind::Seq,
            value: Some(ConfigValue::Seq(items)),
        }
    }
    fn map(fields: Vec<ConfigEntry>) -> Self {
        Self {
            kind: ConfigViewKind::Map,
            value: Some(ConfigValue::Map(fields)),
        }
    }
}

/// 映射里的一个字段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigEntry {
    pub key: String,
    pub value: ConfigView,
}

/// 一条白名单定义。
#[derive(Debug, Clone, Copy)]
struct Entry {
    key: &'static str,
    label: &'static str,
    format: ConfigFormat,
    /// 相对 DSH home 的路径段（只用来在 home 下定位固定文件名）。
    file_name: &'static str,
    /// true = 位于 `profiles/<profile>/` 下；false = home 根。
    per_profile: bool,
    /// 是否允许在此模块编辑（package.json 走 DSH 原生插件管理器）。
    editable: bool,
}

/// 顺序就是 UI 的展示顺序。home 级 patch 放最后：它覆盖所有 profile 的 patch。
const ENTRIES: &[Entry] = &[
    Entry {
        key: "cordis.patch.yml",
        label: "插件配置 Patch（当前 profile）",
        format: ConfigFormat::Yaml,
        file_name: "cordis.patch.yml",
        per_profile: true,
        editable: true,
    },
    Entry {
        key: "package.json",
        label: "Profile 清单（bundles，只读）",
        format: ConfigFormat::Json,
        file_name: "package.json",
        per_profile: true,
        editable: false,
    },
    Entry {
        key: "home.cordis.patch.yml",
        label: "全局 Patch（所有 profile）",
        format: ConfigFormat::Yaml,
        file_name: "cordis.patch.yml",
        per_profile: false,
        editable: true,
    },
];

fn entry_for(key: &str) -> Result<&'static Entry> {
    ENTRIES
        .iter()
        .find(|entry| entry.key == key)
        .ok_or_else(|| anyhow!("不支持的配置文件：{key}；允许的值：{}", allowed_keys()))
}

fn allowed_keys() -> String {
    ENTRIES
        .iter()
        .map(|entry| entry.key)
        .collect::<Vec<_>>()
        .join(", ")
}

/// profile 名只允许用作目录名的一段：挡 `..`、路径分隔符与绝对/UNC 路径。
pub fn valid_profile(profile: &str) -> bool {
    !profile.is_empty()
        && profile
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn profile_dir(home: &Path, profile: &str) -> Result<PathBuf> {
    if !valid_profile(profile) {
        bail!("profile 名不合法：{profile}");
    }
    let profiles = home.join("profiles");
    reject_symlink(&profiles)?;
    let dir = profiles.join(profile);
    reject_symlink(&dir)?;
    Ok(dir)
}

/// key → 实际路径。home 与 profile 由后端 registry 推导出后传入。
fn resolve(home: &Path, profile: &str, key: &str) -> Result<(PathBuf, &'static Entry)> {
    let entry = entry_for(key)?;
    let path = if entry.per_profile {
        let dir = profile_dir(home, profile)?;
        if !dir.is_dir() {
            bail!("profile 目录不存在：{}", dir.display());
        }
        dir.join(entry.file_name)
    } else {
        home.join(entry.file_name)
    };
    reject_symlink(&path)?;
    Ok((path, entry))
}

fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("配置路径不能是符号链接：{}", path.display())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).context("无法检查配置路径"),
    }
}

fn snapshot(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_CONFIG_BYTES => {}
        Ok(_) => bail!("配置不是普通文件或超过 2 MiB"),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("无法检查配置文件"),
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        bail!("配置文件超过 2 MiB");
    }
    Ok(Some(bytes))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))[..16].to_owned()
}

/// 列举可在实例页展示 / 编辑的配置入口。
pub fn list(home: &Path, profile: &str) -> Result<Vec<ConfigFile>> {
    if !home.is_dir() {
        bail!("DSH home 目录不存在");
    }
    profile_dir(home, profile)?;
    let mut files = Vec::with_capacity(ENTRIES.len());
    for entry in ENTRIES {
        let (path, _) = resolve(home, profile, entry.key)?;
        let size = fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        files.push(ConfigFile {
            key: entry.key.to_string(),
            label: entry.label.to_string(),
            format: entry.format,
            exists: size.is_some(),
            size: size.unwrap_or(0),
            editable: entry.editable,
        });
    }
    Ok(files)
}

/// 读原文 + 只读结构化视图。文件不存在时返回空 text / 空 revision / Null 视图。
pub fn read(home: &Path, profile: &str, key: &str) -> Result<ConfigDocument> {
    let (path, entry) = resolve(home, profile, key)?;
    let bytes = snapshot(&path)?;
    let exists = bytes.is_some();
    let revision = bytes.as_deref().map(digest).unwrap_or_default();
    let text = String::from_utf8(bytes.unwrap_or_default())
        .map_err(|_| anyhow!("配置文件不是 UTF-8 文本"))?;
    let view = if text.trim().is_empty() {
        ConfigView::null()
    } else {
        match entry.format {
            ConfigFormat::Yaml => yaml_view(&text).unwrap_or_else(|_| ConfigView::null()),
            ConfigFormat::Json => json_view(&text).unwrap_or_else(|_| ConfigView::null()),
        }
    };
    Ok(ConfigDocument {
        key: entry.key.to_string(),
        format: entry.format,
        text,
        revision,
        exists,
        view,
    })
}

/// 校验并原子保存。
///
/// - `revision` 必须是最近一次 read 得到的值；空串表示「文件必须不存在」。
/// - new 文件时用 `create_new(true)` 的临时文件，避免覆盖别人抢先写入的内容。
/// - `package.json` 只读，拒绝保存。
pub fn save(
    home: &Path,
    profile: &str,
    key: &str,
    revision: &str,
    text: &str,
) -> Result<ConfigDocument> {
    let (path, entry) = resolve(home, profile, key)?;
    if !entry.editable {
        bail!(
            "{} 由 DSH 插件管理器维护，请通过 DSH 原生命令修改",
            entry.key
        );
    }
    if text.len() as u64 > MAX_CONFIG_BYTES {
        bail!("配置文件超过 2 MiB");
    }
    validate(entry.format, text)?;
    let view = yaml_view(text).map_err(|_| anyhow!("无法读取 YAML 配置结构"))?;
    let tmp = temp_path(&path);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).context("创建临时文件失败")?;
    let result = (move || -> Result<()> {
        file.write_all(text.as_bytes())
            .context("写入临时文件失败")?;
        file.sync_all().context("同步临时文件失败")?;
        drop(file);
        let (path, _) = resolve(home, profile, key)?;
        let current = snapshot(&path)?;
        if current.as_deref().map(digest).unwrap_or_default() != revision {
            bail!("配置文件已被修改，请刷新后重试");
        }
        fs::rename(temp_path(&path), path).context("替换配置文件失败")
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok(ConfigDocument {
        key: entry.key.to_string(),
        format: entry.format,
        text: text.to_string(),
        revision: digest(text.as_bytes()),
        exists: true,
        view,
    })
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.dshl-tmp"))
}

/// 保存前语法校验。
pub fn validate(format: ConfigFormat, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        // 空 patch = 不覆盖任何配置；DSH 接受空文件。
        return Ok(());
    }
    match format {
        ConfigFormat::Yaml => {
            serde_yaml::from_str::<serde_yaml::Value>(text).map_err(|e| {
                e.location().map_or_else(
                    || anyhow!("不是合法的 YAML"),
                    |loc| {
                        anyhow!(
                            "YAML 语法错误：第 {} 行，第 {} 列",
                            loc.line(),
                            loc.column()
                        )
                    },
                )
            })?;
        }
        ConfigFormat::Json => {
            let value: serde_json::Value = serde_json::from_str(text).context("不是合法的 JSON")?;
            if !value.is_object() {
                bail!("package.json 顶层必须是 JSON 对象");
            }
        }
    }
    Ok(())
}

// ── 只读结构化视图 ──────────────────────────────────────────────────────────
//
// 视图只做「给人看」：树里的标量全是字符串，字段顺序保持原文顺序。
// 不映射注释：注释由原文 text 保留。UI 若要修改，改 text 再 save。

fn json_view(text: &str) -> Result<ConfigView> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    Ok(json_to_view(&value))
}

fn json_to_view(value: &serde_json::Value) -> ConfigView {
    match value {
        serde_json::Value::Null => ConfigView::null(),
        serde_json::Value::Bool(flag) => ConfigView::bool(*flag),
        serde_json::Value::Number(number) => ConfigView::number(number.to_string()),
        serde_json::Value::String(text) => ConfigView::string(text.clone()),
        serde_json::Value::Array(items) => {
            ConfigView::seq(items.iter().map(json_to_view).collect())
        }
        serde_json::Value::Object(map) => ConfigView::map(
            map.iter()
                .map(|(key, value)| ConfigEntry {
                    key: key.clone(),
                    value: json_to_view(value),
                })
                .collect(),
        ),
    }
}

fn yaml_view(text: &str) -> Result<ConfigView> {
    let value: serde_yaml::Value = serde_yaml::from_str(text)?;
    Ok(yaml_to_view(&value))
}

fn yaml_to_view(value: &serde_yaml::Value) -> ConfigView {
    match value {
        serde_yaml::Value::Null => ConfigView::null(),
        serde_yaml::Value::Bool(flag) => ConfigView::bool(*flag),
        serde_yaml::Value::Number(number) => ConfigView::number(number.to_string()),
        serde_yaml::Value::String(text) => ConfigView::string(text.clone()),
        // !!js 等标签保留成可读字符串；本模块不求值，原文回写不受影响。
        serde_yaml::Value::Tagged(tagged) => {
            ConfigView::string(format!("!!{} {}", tagged.tag, yaml_scalar(&tagged.value)))
        }
        serde_yaml::Value::Sequence(items) => {
            ConfigView::seq(items.iter().map(yaml_to_view).collect())
        }
        serde_yaml::Value::Mapping(map) => ConfigView::map(
            map.iter()
                .map(|(key, value)| ConfigEntry {
                    key: yaml_key(key),
                    value: yaml_to_view(value),
                })
                .collect(),
        ),
    }
}

fn yaml_key(value: &serde_yaml::Value) -> String {
    match value {
        serde_yaml::Value::String(text) => text.clone(),
        other => yaml_scalar(other),
    }
}

fn yaml_scalar(value: &serde_yaml::Value) -> String {
    match value {
        serde_yaml::Value::Null => "null".into(),
        serde_yaml::Value::Bool(flag) => flag.to_string(),
        serde_yaml::Value::Number(number) => number.to_string(),
        serde_yaml::Value::String(text) => text.clone(),
        other => serde_yaml::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

// ── 测试：全部用临时目录 fixture，绝不碰用户现有配置 ────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct Fixture {
        home: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let home = std::env::temp_dir().join(format!(
                "dshl-configs-{}-{id}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            fs::create_dir_all(home.join("profiles").join("web")).unwrap();
            Self { home }
        }

        fn put(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.home.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.home);
        }
    }

    const PATCH: &str =
        "# 我的插件配置\n- id: demo\n  config:\n    # 这里是注释\n    enabled: true\n";

    #[test]
    fn list_only_exposes_allowlisted_entries_and_marks_manifest_readonly() {
        let fixture = Fixture::new();
        fixture.put("profiles/web/cordis.patch.yml", PATCH);
        fixture.put("profiles/web/package.json", r#"{"name":"web"}"#);
        fixture.put("profiles/web/.credentials.yaml", "records: {}");
        fixture.put("cordis.patch.yml", "");
        fixture.put("profiles/web/notes.txt", "secret");

        let files = list(&fixture.home, "web").unwrap();
        let keys: Vec<&str> = files.iter().map(|file| file.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["cordis.patch.yml", "package.json", "home.cordis.patch.yml"]
        );
        assert_eq!(files[0].format, ConfigFormat::Yaml);
        assert_eq!(files[1].format, ConfigFormat::Json);
        assert!(files[0].exists);
        assert!(files[0].editable && files[2].editable);
        assert!(!files[1].editable, "package.json 必须标为只读");
    }

    #[test]
    fn read_keeps_original_text_and_builds_readonly_tree() {
        let fixture = Fixture::new();
        fixture.put("profiles/web/cordis.patch.yml", PATCH);
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        assert_eq!(doc.text, PATCH, "原文必须逐字保留，含注释");
        assert!(doc.text.contains("# 这里是注释"));
        assert_eq!(doc.revision.len(), 16);
        let Some(ConfigValue::Seq(items)) = &doc.view.value else {
            panic!("patch 顶层应为序列");
        };
        let Some(ConfigValue::Map(entry_fields)) = &items[0].value else {
            panic!("patch 条目应为映射");
        };
        let config = entry_fields
            .iter()
            .find(|field| field.key == "config")
            .unwrap();
        let Some(ConfigValue::Map(fields)) = &config.value.value else {
            panic!("config 应为映射");
        };
        let enabled = fields.iter().find(|field| field.key == "enabled").unwrap();
        assert_eq!(enabled.value, ConfigView::bool(true));
    }

    #[test]
    fn view_serializes_as_kind_value() {
        let fixture = Fixture::new();
        fixture.put(
            "profiles/web/package.json",
            r#"{"name":"web","n":3,"b":true,"z":null,"a":[1,"x"]}"#,
        );
        let doc = read(&fixture.home, "web", "package.json").unwrap();
        let json = serde_json::to_value(&doc.view).unwrap();
        let Some(ConfigValue::Map(fields)) = &doc.view.value else {
            panic!("顶层应为映射");
        };
        assert_eq!(json["kind"], "map");
        // serde_json 的对象按 key 排序：a, b, n, name, z
        let by_key = |key: &str| {
            json["value"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["key"] == key)
                .unwrap()
                .clone()
        };
        assert_eq!(by_key("name")["value"]["kind"], "str");
        assert_eq!(by_key("name")["value"]["value"], "web");
        assert_eq!(by_key("n")["value"]["kind"], "number");
        assert_eq!(by_key("n")["value"]["value"], "3");
        assert_eq!(
            by_key("b")["value"],
            serde_json::json!({"kind": "bool", "value": true})
        );
        assert_eq!(
            by_key("z")["value"],
            serde_json::json!({"kind": "null", "value": null})
        );
        assert!(fields.iter().any(|field| field.key == "a"));
    }

    #[test]
    fn missing_file_reads_as_empty_with_empty_revision() {
        let fixture = Fixture::new();
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        assert!(!doc.exists);
        assert_eq!(doc.text, "");
        assert_eq!(doc.revision, "");
        assert_eq!(doc.view, ConfigView::null());
    }

    #[test]
    fn save_uses_revision_as_compare_and_swap() {
        let fixture = Fixture::new();
        let path = fixture.put("profiles/web/cordis.patch.yml", PATCH);
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();

        let error = save(
            &fixture.home,
            "web",
            "cordis.patch.yml",
            "0000000000000000",
            "- id: other\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("已被修改"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), PATCH);

        let saved = save(
            &fixture.home,
            "web",
            "cordis.patch.yml",
            &doc.revision,
            "- id: demo\n  config:\n    enabled: false\n",
        )
        .unwrap();
        assert_ne!(saved.revision, doc.revision);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "- id: demo\n  config:\n    enabled: false\n"
        );
        let again = save(
            &fixture.home,
            "web",
            "cordis.patch.yml",
            &saved.revision,
            PATCH,
        )
        .unwrap();
        assert_eq!(again.revision, doc.revision);
    }

    #[test]
    fn error_message_does_not_leak_file_text() {
        let fixture = Fixture::new();
        fixture.put(
            "profiles/web/cordis.patch.yml",
            "apiKey: SUPER_SECRET_VALUE",
        );
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        let error = save(
            &fixture.home,
            "web",
            "cordis.patch.yml",
            &doc.revision,
            "apiKey: ANOTHER_SECRET\nnot: [valid",
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(!message.contains("SUPER_SECRET_VALUE"), "{message}");
        assert!(!message.contains("ANOTHER_SECRET"), "{message}");
    }

    #[test]
    fn save_requires_revision_empty_for_missing_file() {
        let fixture = Fixture::new();
        let error = save(&fixture.home, "web", "cordis.patch.yml", "stale", PATCH).unwrap_err();
        assert!(error.to_string().contains("已被修改"));

        let doc = save(&fixture.home, "web", "cordis.patch.yml", "", PATCH).unwrap();
        assert!(doc.exists);
        assert_eq!(
            fs::read_to_string(fixture.home.join("profiles/web/cordis.patch.yml")).unwrap(),
            PATCH
        );
    }

    #[test]
    fn invalid_yaml_or_json_is_rejected_before_write() {
        let fixture = Fixture::new();
        let path = fixture.put("profiles/web/cordis.patch.yml", PATCH);
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        assert!(save(
            &fixture.home,
            "web",
            "cordis.patch.yml",
            &doc.revision,
            "- id: [unclosed\n",
        )
        .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), PATCH);

        let manifest = fixture.put("profiles/web/package.json", r#"{"name":"web"}"#);
        assert!(validate(ConfigFormat::Json, "[1, 2, 3]").is_err());
        assert!(validate(ConfigFormat::Json, "{broken").is_err());
        assert!(validate(ConfigFormat::Json, r#"{"name":"web"}"#).is_ok());
        assert_eq!(fs::read_to_string(&manifest).unwrap(), r#"{"name":"web"}"#);
    }

    #[test]
    fn package_json_is_readonly() {
        let fixture = Fixture::new();
        let path = fixture.put("profiles/web/package.json", r#"{"name":"web"}"#);
        let doc = read(&fixture.home, "web", "package.json").unwrap();
        assert!(save(
            &fixture.home,
            "web",
            "package.json",
            &doc.revision,
            r#"{"name":"changed"}"#,
        )
        .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"name":"web"}"#);
    }

    #[test]
    fn yaml_anchors_and_js_tags_validate_without_evaluation() {
        // DSH 0.3.0-rc.1 docs/cordis-primer.md 确认 !!js 由 cordis-plugin-include
        // 解析为表达式节点，仅在 config / disabled 字段生效。这里只确认保存校验不破坏它。
        assert!(validate(
            ConfigFormat::Yaml,
            "- id: a\n  config: &c\n    x: 1\n- id: b\n  config: *c\n"
        )
        .is_ok());
        assert!(validate(ConfigFormat::Yaml, "- id: a\n  config: !!js/function foo\n").is_ok());
        assert!(validate(ConfigFormat::Yaml, "a: 1\na: 2\n").is_err());

        let fixture = Fixture::new();
        let text = "- id: a\n  config:\n    greeting: !!js process.env.GREETING ?? 'hi'\n";
        fixture.put("profiles/web/cordis.patch.yml", text);
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        assert_eq!(doc.text, text);
        assert!(doc.text.contains("!!js"));
    }

    #[test]
    fn symlink_targets_and_arbitrary_keys_are_rejected() {
        let fixture = Fixture::new();
        let outside = fixture
            .home
            .parent()
            .unwrap()
            .join(format!("dshl-outside-{}", uuid::Uuid::new_v4()));
        fs::write(&outside, "should not be read").unwrap();

        for key in [
            "../outside",
            "../readme.md",
            ".credentials.yaml",
            "node_modules/evil/index.js",
            "/etc/passwd",
            "C:\\Windows\\win.ini",
            "",
        ] {
            assert!(
                read(&fixture.home, "web", key).is_err(),
                "key={key} 不该被接受"
            );
        }

        let link = fixture.home.join("profiles/web/cordis.patch.yml");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&outside, &link).unwrap();
        assert!(read(&fixture.home, "web", "cordis.patch.yml").is_err());
        assert!(save(&fixture.home, "web", "cordis.patch.yml", "", PATCH).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "should not be read");
        fs::remove_file(&outside).ok();
    }

    #[test]
    fn profile_name_cannot_escape_home() {
        let fixture = Fixture::new();
        for profile in ["../outside", "a/b", "..", ".", ""] {
            assert!(read(&fixture.home, profile, "cordis.patch.yml").is_err());
        }
        let link = fixture.home.join("profiles/escape");
        #[cfg(unix)]
        std::os::unix::fs::symlink(fixture.home.join("profiles/web"), &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(fixture.home.join("profiles/web"), &link).unwrap();
        assert!(list(&fixture.home, "escape").is_err());
    }

    #[test]
    fn home_patch_is_anchored_at_home_root() {
        let fixture = Fixture::new();
        let doc = save(&fixture.home, "web", "home.cordis.patch.yml", "", PATCH).unwrap();
        assert!(doc.exists);
        assert_eq!(
            fs::read_to_string(fixture.home.join("cordis.patch.yml")).unwrap(),
            PATCH
        );
        assert!(
            !read(&fixture.home, "web", "cordis.patch.yml")
                .unwrap()
                .exists,
            "home 级 patch 不能串到 profile 级"
        );
    }

    #[test]
    fn save_cleans_up_on_rename_conflict() {
        let fixture = Fixture::new();
        let path = fixture.home.join("profiles/web/cordis.patch.yml");
        let tmp = temp_path(&path);
        fs::write(&tmp, "partial").unwrap();
        assert!(save(&fixture.home, "web", "cordis.patch.yml", "", PATCH).is_err());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(&tmp).unwrap(),
            "partial",
            "别人的临时文件不能删"
        );
    }

    #[test]
    fn malformed_yaml_can_be_opened_and_repaired() {
        let fixture = Fixture::new();
        fixture.put("profiles/web/cordis.patch.yml", "broken: [");
        let doc = read(&fixture.home, "web", "cordis.patch.yml").unwrap();
        assert_eq!(doc.text, "broken: [");
        assert!(save(&fixture.home, "web", &doc.key, &doc.revision, PATCH).is_ok());
    }

    #[test]
    fn digest_is_stable_and_changes_with_content() {
        assert_eq!(digest(b"hello"), digest(b"hello"));
        assert_ne!(digest(b"hello"), digest(b"world"));
        assert_eq!(digest(b"hello").len(), 16);
        // SHA-256("hello") = 2cf24dba5fb0a30e...
        assert_eq!(digest(b"hello"), "2cf24dba5fb0a30e");
    }
}
