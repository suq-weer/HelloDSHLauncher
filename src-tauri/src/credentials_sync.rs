//! 账号登录态的跨实例共享（方案 B：只共享账号记录）。
//!
//! DSH 的 `.credentials.yaml` 是一个 v1 文档，`records` 下按 `CredentialKey` 存条目。
//! 打开实例首次运行生成的文档里，除了账号 grant 还有两条与浏览器会话绑定的密钥：
//!
//! ```yaml
//! records:
//!   client-connection/browser-session:        # 本实例自己的浏览器会话密钥
//!   client-remote-connection/browser-session:
//!   deepseek-account-platform/default:        # 账号登录态 ← 这个才该共享
//!   deepseek-account-platform/device:         # 账号设备 id ← 这个也该共享
//! ```
//!
//! 所以不能整个文件共享（那会把浏览器会话密钥也共用），而是：
//!
//! - 共享文件 `shared/.credentials.yaml` 只保留 `deepseek-account-platform/*` 前缀的条目；
//! - 每个实例的启动前，把共享文件里的账号条目合并进该实例自己的凭据文件，实例自身的
//!   浏览器会话密钥保持不动；
//! - 实例运行期间 DSH 写回自己的文件，账号条目变化由启动器在停止后回写共享文件。
//!
//! 合并是「账号条目以共享为准，其余条目以实例为准」，因此实例之间不会互相覆盖会话密钥。

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// 只共享这个前缀下的凭据条目。
pub const SHARED_PREFIX: &str = "deepseek-account-platform/";

/// 凭据文档的 v1 布局。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CredentialsDoc {
    pub version: u32,
    #[serde(default)]
    pub refs: BTreeMap<String, String>,
    #[serde(default)]
    pub records: BTreeMap<String, serde_yaml::Value>,
}

impl CredentialsDoc {
    /// 一份空文档（version 1）。对外公开给需要组装/修改 refs 的调用方。
    pub fn new() -> Self {
        Self {
            version: 1,
            refs: BTreeMap::new(),
            records: BTreeMap::new(),
        }
    }

    fn empty() -> Self {
        Self::new()
    }

    /// 只保留可共享的条目。
    ///
    /// 两类东西共享：
    /// 1. 账号记录（`deepseek-account-platform/` 前缀）——各实例登录态一致；
    /// 2. 模型密钥引用——`refs` 里的键是环境变量名（如 `MY_PROVIDER_API_KEY`），
    ///    providers 配置里用 `apiKeyEnv` 指过来，所以密钥也必须共享，
    ///    否则其他实例拿到 providers 却解不开密钥。
    ///
    /// 其余（尤其 client-connection 的 browser-session）刻意留在实例内。
    fn shareable_only(&self, shared_refs: &BTreeSet<String>) -> Self {
        let mut doc = Self::empty();
        for (key, value) in &self.records {
            if key.starts_with(SHARED_PREFIX) {
                doc.records.insert(key.clone(), value.clone());
            }
        }
        for (key, value) in &self.refs {
            if shared_refs.contains(key) {
                doc.refs.insert(key.clone(), value.clone());
            }
        }
        doc
    }

    /// 是否含有账号条目。
    pub fn has_account(&self) -> bool {
        self.records.keys().any(|k| k.starts_with(SHARED_PREFIX))
    }
}

/// 读一份凭据文档；文件不存在返回 `None`，存在但为空返回空文档。
pub fn read_doc(path: &Path) -> Result<Option<CredentialsDoc>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).context("读取凭据文件失败")?;
    if text.trim().is_empty() {
        return Ok(Some(CredentialsDoc::empty()));
    }
    let doc: CredentialsDoc = serde_yaml::from_str(&text).context("解析凭据文件失败")?;
    Ok(Some(doc))
}

/// 以 0600 写一份凭据文档。
pub fn write_doc(path: &Path, doc: &CredentialsDoc) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_yaml::to_string(doc)?;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&tmp, text)?;
    restrict_permissions(&tmp)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    assert_owner_only(path)?;
    Ok(())
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

/// 凭据文件必须是仅所有者可读，写完后确认一次。
fn assert_owner_only(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            tracing::error!(path = %path.display(), mode = format!("{mode:o}"), "凭据文件权限过宽");
            anyhow::bail!("凭据文件权限过宽（{mode:o}），应为 600");
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

/// 启动前的合并：把共享文件里的可共享条目写进实例自己的凭据文件。
///
/// `shared_refs` 是调用方登记的「属于共享模型配置的密钥引用名」。
/// 实例文件不存在时新建；存在时只覆盖账号前缀的记录与这份引用名单里的 refs，
/// 其余（含 browser-session）原样保留。返回是否有内容被写入。
pub fn merge_into_instance(shared: &Path, instance: &Path, shared_refs: &BTreeSet<String>) -> Result<bool> {
    let shared_doc = match read_doc(shared)? {
        Some(doc) => {
            let filtered = doc.shareable_only(shared_refs);
            // 没有账号、也没有任何共享密钥时，实例照旧用自己那份。
            if !filtered.has_account() && filtered.refs.is_empty() {
                return Ok(false);
            }
            filtered
        }
        None => return Ok(false),
    };
    let mut instance_doc = read_doc(instance)?.unwrap_or_else(CredentialsDoc::empty);
    if instance_doc.version == 0 {
        instance_doc.version = 1;
    }
    for (key, value) in &shared_doc.records {
        instance_doc.records.insert(key.clone(), value.clone());
    }
    for (key, value) in &shared_doc.refs {
        instance_doc.refs.insert(key.clone(), value.clone());
    }
    write_doc(instance, &instance_doc)?;
    tracing::debug!(
        records = shared_doc.records.len(),
        refs = shared_doc.refs.len(),
        instance_total = instance_doc.records.len(),
        "共享条目已并入实例凭据"
    );
    Ok(true)
}

/// 停止后的回收：把实例凭据文件里的账号条目写回共享文件。
///
/// 实例可能在此期间完成了登录或登出，所以这一步不能省。返回共享文件是否发生变化。
pub fn harvest_from_instance(instance: &Path, shared: &Path, shared_refs: &BTreeSet<String>) -> Result<bool> {
    let Some(instance_doc) = read_doc(instance)? else {
        return Ok(false);
    };
    if !instance_doc.has_account() && instance_doc.refs.is_empty() {
        return Ok(false);
    }
    let shareable = instance_doc.shareable_only(shared_refs);
    if !shareable.has_account() && shareable.refs.is_empty() {
        return Ok(false);
    }
    let existing = read_doc(shared)?.unwrap_or_else(CredentialsDoc::empty);
    if same_shareable_entries(&existing, &shareable, shared_refs) {
        return Ok(false);
    }
    write_doc(shared, &shareable)?;
    tracing::info!(
        records = shareable.records.len(),
        refs = shareable.refs.len(),
        "实例可共享条目已回写到共享文件"
    );
    Ok(true)
}

fn same_shareable_entries(left: &CredentialsDoc, right: &CredentialsDoc, shared_refs: &BTreeSet<String>) -> bool {
    let left = left.shareable_only(shared_refs);
    let right = right.shareable_only(shared_refs);
    if left.records.len() != right.records.len() || left.refs.len() != right.refs.len() {
        return false;
    }
    left.records.iter().zip(right.records.iter()).all(|((lk, lv), (rk, rv))| {
        lk == rk && serde_yaml::to_string(lv).ok() == serde_yaml::to_string(rv).ok()
    }) && left.refs == right.refs
}

/// 该实例当前是否已经登录（共享文件里有账号条目）。
pub fn shared_has_login(shared: &Path) -> bool {
    read_doc(shared)
        .ok()
        .flatten()
        .is_some_and(|doc| doc.has_account())
}

/// 实例凭据文件路径。
pub fn instance_credentials(instance_home: &Path) -> PathBuf {
    instance_home.join(".credentials.yaml")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dshl-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn doc_with(entries: &[(&str, &str)]) -> CredentialsDoc {
        let mut doc = CredentialsDoc::empty();
        for (key, value) in entries {
            doc.records.insert(
                (*key).to_string(),
                serde_yaml::from_str(&format!("kind: grant\npayload:\n  secret: {value}")).unwrap(),
            );
        }
        doc
    }

    #[test]
    fn account_only_keeps_account_entries() {
        let doc = doc_with(&[
            ("client-connection/browser-session", "abc"),
            ("deepseek-account-platform/default", "token-1"),
            ("deepseek-account-platform/device", "dev-1"),
        ]);
        let filtered = doc.shareable_only(&BTreeSet::new());
        assert_eq!(filtered.records.len(), 2);
        assert!(filtered.records.contains_key("deepseek-account-platform/default"));
        assert!(!filtered.records.contains_key("client-connection/browser-session"));
    }

    #[test]
    fn merge_keeps_instance_session_keys() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");

        // 实例自己的浏览器会话密钥
        write_doc(
            &instance,
            &doc_with(&[("client-connection/browser-session", "own-secret")]),
        )
        .unwrap();
        // 共享文件里的账号条目
        write_doc(
            &shared,
            &doc_with(&[("deepseek-account-platform/default", "shared-token")]),
        )
        .unwrap();

        assert!(merge_into_instance(&shared, &instance, &BTreeSet::new()).unwrap());

        let merged = read_doc(&instance).unwrap().unwrap();
        // 账号条目被合进来
        assert!(merged.records.contains_key("deepseek-account-platform/default"));
        // 实例自己的会话密钥没被冲掉
        let session = merged.records.get("client-connection/browser-session").unwrap();
        let rendered = serde_yaml::to_string(session).unwrap();
        assert!(rendered.contains("own-secret"), "实例自己的会话密钥必须保留");
    }

    #[test]
    fn merge_creates_instance_file_when_absent() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");
        write_doc(
            &shared,
            &doc_with(&[("deepseek-account-platform/default", "token")]),
        )
        .unwrap();

        assert!(merge_into_instance(&shared, &instance, &BTreeSet::new()).unwrap());
        let doc = read_doc(&instance).unwrap().unwrap();
        assert_eq!(doc.version, 1);
        assert!(doc.has_account());
    }

    #[test]
    fn merge_reports_false_when_shared_has_no_account() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");
        write_doc(&shared, &doc_with(&[("client-connection/browser-session", "x")])).unwrap();
        assert!(!merge_into_instance(&shared, &instance, &BTreeSet::new()).unwrap());
    }

    #[test]
    fn harvest_writes_only_account_entries() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");
        write_doc(
            &instance,
            &doc_with(&[
                ("client-connection/browser-session", "browser"),
                ("deepseek-account-platform/default", "token"),
            ]),
        )
        .unwrap();

        assert!(harvest_from_instance(&instance, &shared, &BTreeSet::new()).unwrap());
        let harvested = read_doc(&shared).unwrap().unwrap();
        assert_eq!(harvested.records.len(), 1);
        assert!(!harvested.records.contains_key("client-connection/browser-session"));
    }

    /// 共享 providers 引用的密钥必须跟着走，否则实例拿到 providers 也解不开密钥。
    #[test]
    fn merge_shares_registered_key_refs() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");

        let mut doc = CredentialsDoc::empty();
        doc.refs.insert("MY_PROVIDER_API_KEY".into(), "sk-secret".into());
        doc.refs.insert("SOMEONE_ELSE_KEY".into(), "sk-other".into());
        write_doc(&shared, &doc).unwrap();

        // 只登记 MY_PROVIDER_API_KEY 为共享
        let mut shared_refs = BTreeSet::new();
        shared_refs.insert("MY_PROVIDER_API_KEY".to_string());

        assert!(merge_into_instance(&shared, &instance, &shared_refs).unwrap());
        let merged = read_doc(&instance).unwrap().unwrap();
        assert_eq!(
            merged.refs.get("MY_PROVIDER_API_KEY").map(String::as_str),
            Some("sk-secret"),
            "登记过的密钥引用应当被合并"
        );
        assert!(
            !merged.refs.contains_key("SOMEONE_ELSE_KEY"),
            "未登记的引用不应被合并"
        );
    }

    /// 浏览器会话密钥永远不该进共享文件。
    #[test]
    fn browser_session_keys_never_shared() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");
        write_doc(
            &instance,
            &doc_with(&[
                ("client-connection/browser-session", "browser"),
                ("deepseek-account-platform/default", "token"),
            ]),
        )
        .unwrap();

        let mut refs = BTreeSet::new();
        refs.insert("ANY_KEY".to_string());
        assert!(harvest_from_instance(&instance, &shared, &refs).unwrap());

        let harvested = read_doc(&shared).unwrap().unwrap();
        assert!(
            !harvested.records.contains_key("client-connection/browser-session"),
            "会话密钥不能进共享文件"
        );
        assert!(harvested.records.contains_key("deepseek-account-platform/default"));
    }

    #[test]
    fn harvest_is_idempotent() {
        let dir = temp_dir();
        let shared = dir.join("shared.yaml");
        let instance = dir.join("instance.yaml");
        write_doc(
            &instance,
            &doc_with(&[("deepseek-account-platform/default", "token")]),
        )
        .unwrap();

        assert!(harvest_from_instance(&instance, &shared, &BTreeSet::new()).unwrap());
        // 第二次没有变化
        assert!(!harvest_from_instance(&instance, &shared, &BTreeSet::new()).unwrap());
    }
}
