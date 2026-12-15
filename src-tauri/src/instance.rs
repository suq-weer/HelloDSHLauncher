//! 实例创建、列举、更新、删除，以及实例自身的 profile 骨架。

use std::fs;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

use crate::{
    credentials_sync, dirs, providers, registry,
    registry::{InstanceConfig, InstanceInfo},
};

/// 创建实例并初始化目录骨架。
pub fn create(
    name: &str,
    config: InstanceConfig,
    settings: &registry::Settings,
) -> Result<InstanceInfo> {
    let id = registry::sanitize_id(name);
    if id.is_empty() {
        bail!("实例名不能为空，也不能只包含非法字符");
    }
    if !registry::is_safe_id(&id) {
        bail!("实例名不合法");
    }

    let mut registry = registry::load()?;
    if registry.instances.iter().any(|item| item.id == id) {
        bail!("实例 {id} 已存在");
    }
    if config.version.trim().is_empty() {
        bail!("请先选择一个 dsh 版本");
    }
    let mut config = config;
    if config.profile.trim().is_empty() {
        config.profile = "web".to_string();
    }
    // 只支持 web：其余 shipped profile 与启动器的进程模型不兼容
    //（headless 跑完即退、acp/sdk/sdk-minimal 的 stdout 被协议占用）。
    // 见仓库 .docs/profile-support.md。前端已限制，这里再挡一次，
    // 避免绕过 UI 直接调命令创建出启动不了的实例。
    // 顺序上先于版本校验：参数不合法时不该再报「版本未安装」这类环境问题。
    config.profile = config.profile.trim().to_ascii_lowercase();
    if config.profile != "web" {
        bail!(
            "profile \"{}\" 暂不支持；当前只支持 web。\
             headless / acp / sdk / sdk-minimal 的适配待办见 .docs/profile-support.md",
            config.profile
        );
    }

    // 版本必须已安装，避免创建出启动不了的实例。
    crate::versions::require_installed(&config.version)?;

    let dir = dirs::instance_dir(&id)?;
    if dir.exists() {
        // 目录存在但注册表没有：多半是上次删除残留，先清掉。
        fs::remove_dir_all(&dir).context("清理残留实例目录失败")?;
    }

    let home = dirs::instance_home(&id)?;
    let workspace = dirs::instance_workspace(&id)?;
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&workspace)?;
    tracing::debug!(
        id = %id,
        home = %home.display(),
        workspace = %workspace.display(),
        profile = %config.profile,
        "实例目录骨架已建立"
    );

    write_profile_skeleton(&home, &config.profile)?;
    write_launcher_patch(&id, &config, settings)?;

    let info = InstanceInfo {
        id: id.clone(),
        name: name.trim().to_string(),
        created_at: now_rfc3339(),
        path: format!("instances/{id}"),
        config,
    };
    fs::write(
        dir.join("instance.json"),
        serde_json::to_string_pretty(&info)?,
    )?;

    registry.instances.push(info.clone());
    registry::save(&registry)?;
    Ok(info)
}

/// 写入 profile 骨架。
///
/// **关键：不要预写 `package.json`。**
/// dsh 只在该文件不存在时按 shipped 模板初始化 bundles（web = base + web-app）。
/// 一旦我们自己写了一份 `bundles: []`，dsh 就认为 profile 已初始化并照用空列表 ——
/// 空 bundles 不挂载任何插件，进程会「退出码 0 但什么都没起」，表现为假成功。
/// 所以这里只建目录；`cordis.patch.yml` 也可留给 dsh；`pnpm-workspace.yaml` 由 dsh 写。
fn write_profile_skeleton(home: &Path, profile: &str) -> Result<()> {
    let profile_dir = home.join("profiles").join(profile);
    fs::create_dir_all(&profile_dir)?;
    Ok(())
}

/// 生成该实例每次启动必传的 overlay。
///
/// 覆盖 `workspace-controller` 的 `documentsDirectory`，让 DSH 首次启动时创建的默认工作区
/// 落到实例自己的 `documents/` 目录内（沙箱可写），而不是宿主 `~/Documents/deepseek-harness`。
/// DSH 会在该目录下拼上固定的 `deepseek-harness/default-workspace` 后缀。
pub fn write_launcher_patch(
    id: &str,
    _config: &InstanceConfig,
    _settings: &registry::Settings,
) -> Result<()> {
    let path = dirs::instance_patch(id)?;
    let documents = dirs::instance_documents(id)?;
    // 独立调用（如补写旧实例 overlay）时目录可能不存在，先建好再写。
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("创建实例 overlay 目录失败")?;
    }
    fs::create_dir_all(&documents).context("创建实例 documents 目录失败")?;

    let content = render_launcher_patch(&documents)?;
    fs::write(&path, content).context("写入实例 overlay 失败")?;
    Ok(())
}

/// 把 documentsDirectory 渲染成完整的 overlay 文本。抽成纯函数便于独立验证序列化结果。
fn render_launcher_patch(documents: &Path) -> Result<String> {
    // patch 的 `config` 是整体替换（不做深合并），所以必须补齐 workspace-controller
    // 声明的全部 config 字段，否则 documentsLookupTimeoutMs 的默认值会丢失。
    let mut config = serde_yaml::Mapping::new();
    config.insert(
        serde_yaml::Value::String("documentsDirectory".into()),
        serde_yaml::Value::String(documents.to_string_lossy().to_string()),
    );
    config.insert(
        serde_yaml::Value::String("documentsLookupTimeoutMs".into()),
        serde_yaml::Value::Number(10_000.into()),
    );
    let mut entry = serde_yaml::Mapping::new();
    entry.insert(
        serde_yaml::Value::String("id".into()),
        serde_yaml::Value::String("workspace-controller".into()),
    );
    entry.insert(
        serde_yaml::Value::String("config".into()),
        serde_yaml::Value::Mapping(config),
    );
    let patch = serde_yaml::Value::Sequence(vec![serde_yaml::Value::Mapping(entry)]);
    let body = serde_yaml::to_string(&patch).context("序列化实例 overlay 失败")?;
    Ok(format!(
        "# 由启动器生成：该实例的启动 overlay。手改会在下次启动时被覆盖。\n{body}"
    ))
}

/// 列出全部实例（注册表顺序）。
pub fn list() -> Result<Vec<InstanceInfo>> {
    Ok(registry::load()?.instances)
}

/// 读单个实例。
pub fn get(id: &str) -> Result<Option<InstanceInfo>> {
    let path = dirs::instance_dir(id)?.join("instance.json");
    if !path.exists() {
        return Ok(None);
    }
    let data = fs::read_to_string(&path)?;
    Ok(Some(serde_json::from_str(&data)?))
}

/// 更新实例名称与配置。
pub fn update(id: &str, name: Option<String>, config: Option<InstanceConfig>) -> Result<InstanceInfo> {
    let mut info = get(id)?.ok_or_else(|| anyhow!("实例 {id} 不存在"))?;
    let settings = registry::load()?.settings;

    if let Some(name) = name {
        if !name.trim().is_empty() {
            info.name = name.trim().to_string();
        }
    }
    if let Some(config) = config {
        // 换版本前先确认目标版本已装。
        if !config.version.trim().is_empty() {
            crate::versions::require_installed(&config.version)?;
        }
        let profile = if config.profile.trim().is_empty() {
            "web".to_string()
        } else {
            config.profile.trim().to_ascii_lowercase()
        };
        // 与创建一致：只允许 web，见 .docs/profile-support.md。
        if profile != "web" {
            bail!(
                "profile \"{profile}\" 暂不支持；当前只支持 web。\
                 其余 profile 的适配待办见 .docs/profile-support.md"
            );
        }
        info.config = config;
        info.config.profile = profile;
    }

    fs::write(
        dirs::instance_dir(id)?.join("instance.json"),
        serde_json::to_string_pretty(&info)?,
    )?;
    write_launcher_patch(id, &info.config, &settings)?;

    let mut registry = registry::load()?;
    if let Some(entry) = registry.instances.iter_mut().find(|item| item.id == id) {
        *entry = info.clone();
    }
    registry::save(&registry)?;
    Ok(info)
}

/// 删除实例：先移入 trash 再登记注销，不直接物理删除用户数据。
pub fn delete(id: &str) -> Result<()> {
    if !registry::is_safe_id(id) {
        bail!("实例 id 不合法");
    }
    let mut registry = registry::load()?;
    if !registry.instances.iter().any(|item| item.id == id) {
        bail!("实例 {id} 不存在");
    }
    // 运行中的实例不允许删除。
    if crate::runner::is_running(id) {
        bail!("实例正在运行，请先停止");
    }

    let dir = dirs::instance_dir(id)?;
    if dir.exists() {
        let stamp = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
        let target = dirs::trash()?.join(format!("{id}-{stamp}"));
        fs::rename(&dir, &target).context("移动实例目录到回收站失败")?;
        tracing::info!(
            id = %id,
            from = %dir.display(),
            to = %target.display(),
            "实例目录已移入回收站"
        );
    }

    registry.instances.retain(|item| item.id != id);
    registry::save(&registry)?;
    Ok(())
}

/// 启动前准备：合并共享账号凭据。
pub fn prepare_launch(id: &str) -> Result<Option<PathBuf>> {
    let info = get(id)?.ok_or_else(|| anyhow!("实例 {id} 不存在"))?;
    let home = dirs::instance_home(id)?;
    fs::create_dir_all(&home)?;

    if info.config.share_credentials {
        let shared = dirs::shared_credentials()?;
        let instance = credentials_sync::instance_credentials(&home);
        let key_refs = shared_key_refs();
        match credentials_sync::merge_into_instance(&shared, &instance, &key_refs) {
            Ok(true) => tracing::info!(
                instance = %id,
                shared = %shared.display(),
                "共享账号条目已合并进实例凭据文件"
            ),
            Ok(false) => tracing::debug!(
                instance = %id,
                "共享文件里没有账号条目，实例凭据保持不变"
            ),
            Err(error) => {
                // 合并失败不该阻断启动：实例用自己已有的凭据也能跑，只是没登录态。
                tracing::warn!(instance = %id, "合并共享账号失败，继续启动：{error}");
            }
        }
    } else {
        tracing::debug!(instance = %id, "该实例不共享登录态，跳过凭据合并");
    }
    Ok(Some(home))
}

/// 停止后回收：把账号条目写回共享文件。
pub fn harvest_credentials(id: &str) -> Result<bool> {
    let info = match get(id)? {
        Some(info) => info,
        None => return Ok(false),
    };
    if !info.config.share_credentials {
        return Ok(false);
    }
    let home = dirs::instance_home(id)?;
    let instance = credentials_sync::instance_credentials(&home);
    let shared = dirs::shared_credentials()?;
    let key_refs = shared_key_refs();
    credentials_sync::harvest_from_instance(&instance, &shared, &key_refs)
}

/// 共享 providers 是否可读（用于界面显示状态）。
pub fn providers_patch_path() -> Result<std::path::PathBuf> {
    dirs::shared_providers_patch()
}

/// 写共享 providers。
pub fn set_providers(providers_yaml: &str) -> Result<()> {
    providers::validate_providers(providers_yaml)?;
    let path = dirs::shared_providers_patch()?;
    providers::write_patch(&path, providers_yaml)
}

/// 读共享 providers。
pub fn get_providers() -> Result<String> {
    let path = dirs::shared_providers_patch()?;
    providers::read_providers(&path)
}


/// 读共享 providers 的结构化条目，供模型页渲染。
pub fn get_provider_entries() -> Result<Vec<providers::ProviderEntry>> {
    providers::parse_entries(&get_providers()?)
}

/// 用结构化条目覆盖共享 providers。
pub fn set_provider_entries(entries: &[providers::ProviderEntry]) -> Result<()> {
    let yaml = providers::render_entries(entries)?;
    set_providers(&yaml)
}

/// 保存/更新单个提供商：按 provider 名替换或追加，其余条目不动。
pub fn upsert_provider(entry: providers::ProviderEntry) -> Result<()> {
    if entry.provider.trim().is_empty() {
        anyhow::bail!("provider 名不能为空");
    }
    let mut entries = get_provider_entries()?;
    match entries.iter_mut().find(|item| item.provider == entry.provider) {
        Some(existing) => *existing = entry,
        None => entries.push(entry),
    }
    entries.sort_by(|a, b| a.provider.cmp(&b.provider));
    set_provider_entries(&entries)
}

/// 删除一个提供商。
pub fn remove_provider(provider: &str) -> Result<()> {
    let mut entries = get_provider_entries()?;
    let before = entries.len();
    entries.retain(|item| item.provider != provider);
    if entries.len() == before {
        anyhow::bail!("没有名为 {provider} 的模型提供商");
    }
    set_provider_entries(&entries)
}

/// 判断某 provider 是否已配置可用。
///
/// 与 dsh 原版 `providerUsable` 同义：有 apiKeyEnv 就必须真正存着对应密钥；
/// 没有 apiKeyEnv 视为走原生认证，不欠密钥。密钥是否存在需要查共享凭据文件。
pub fn provider_usable(entry: &providers::ProviderEntry, key_present: bool) -> bool {
    match entry.api_key_env.as_deref() {
        Some(reference) if !reference.trim().is_empty() => key_present,
        _ => true,
    }
}


/// 从共享 providers 配置里取出所有 `apiKeyEnv` 引用名。
///
/// 这些 ref 指向共享凭据文件里的密钥；启动实例时要把它们一并合并进去，
/// 否则实例拿到了 providers 却解不开密钥。
pub fn shared_key_refs() -> std::collections::BTreeSet<String> {
    let mut refs = std::collections::BTreeSet::new();
    let Ok(entries) = get_provider_entries() else {
        return refs;
    };
    for entry in entries {
        if let Some(reference) = entry.api_key_env {
            if !reference.trim().is_empty() {
                refs.insert(reference);
            }
        }
    }
    refs
}


/// 查共享凭据文件里某条密钥引用是否已配置（不返回值本身）。
pub fn key_ref_configured(reference: &str) -> bool {
    let Ok(path) = dirs::shared_credentials() else { return false };
    credentials_sync::read_doc(&path)
        .ok()
        .flatten()
        .and_then(|doc| doc.refs.get(reference).cloned())
        .is_some_and(|value| !value.trim().is_empty())
}

/// 写入/更新一条共享密钥引用。空值表示删除。
pub fn set_key_ref(reference: &str, value: &str) -> Result<()> {
    let reference = reference.trim();
    if reference.is_empty() {
        anyhow::bail!("密钥引用名不能为空");
    }
    // 与 dsh 的 CredentialRef 语法一致：POSIX 标识符。
    let valid = reference
        .chars()
        .next()
        .map(|c| c.is_ascii_alphabetic() || c == '_')
        .unwrap_or(false)
        && reference
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        anyhow::bail!("密钥引用名不合法（应为字母或下划线开头，只含字母数字下划线）：{reference}");
    }

    let path = dirs::shared_credentials()?;
    let mut doc = credentials_sync::read_doc(&path)?.unwrap_or_else(credentials_sync::CredentialsDoc::new);
    if value.trim().is_empty() {
        doc.refs.remove(reference);
    } else {
        doc.refs.insert(reference.to_string(), value.to_string());
    }
    credentials_sync::write_doc(&path, &doc)
}

/// 读共享凭据里某条密钥引用的**真实值**。
///
/// 仅供「探测模型列表」这类必须带着密钥发请求的路径使用；
/// 绝不返回给前端（前端只拿得到 configured 与否）。
pub fn read_key_ref(reference: &str) -> Option<String> {
    let path = dirs::shared_credentials().ok()?;
    credentials_sync::read_doc(&path)
        .ok()
        .flatten()
        .and_then(|doc| doc.refs.get(reference).cloned())
        .filter(|value| !value.trim().is_empty())
}

fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

use std::path::PathBuf;

#[cfg(test)]
mod tests {
    use super::*;

    /// 当前只支持 web：其余 profile 必须在创建阶段就被拒绝，
    /// 不能等到启动时才暴露（见 .docs/profile-support.md）。
    #[test]
    fn rejects_non_web_profiles() {
        for profile in ["headless", "acp", "sdk", "sdk-minimal", "desktop"] {
            let settings = registry::Settings::default();
            let config = InstanceConfig {
                version: "0.0.0-test".into(),
                profile: profile.into(),
                ..Default::default()
            };
            let error = create("dshl-test-reject", config, &settings)
                .expect_err("非 web profile 应当被拒绝");
            let message = error.to_string();
            assert!(
                message.contains("暂不支持"),
                "profile {profile} 的报错应说明暂不支持，实际：{message}"
            );
        }
    }

    /// 大小写与空白都要归一化后再判断，避免 "WEB " 这类输入被误拒。
    #[test]
    fn normalizes_profile_before_checking() {
        // 版本不存在，这里只验证 profile 校验发生在版本校验之前不会误判 web。
        let settings = registry::Settings::default();
        let config = InstanceConfig {
            version: "0.0.0-test".into(),
            profile: "  WEB  ".into(),
            ..Default::default()
        };
        let error = create("dshl-test-normalize", config, &settings)
            .expect_err("版本未安装应当失败");
        // 报错应来自版本检查，而不是 profile 检查
        assert!(
            !error.to_string().contains("暂不支持"),
            "web（含大小写/空白）不应被判为不支持，实际：{}",
            error
        );
    }

    /// overlay 必须覆盖 workspace-controller 的 documentsDirectory 指向实例内目录，
    /// 并补齐 config 全字段（patch 的 config 是整体替换，不深合并）。
    #[test]
    fn launcher_patch_overrides_documents_directory_with_full_config() {
        let documents = Path::new("/tmp/dshl-patch-demo/instances/demo/documents");
        let text = render_launcher_patch(documents).expect("渲染 overlay 失败");

        // 过滤掉注释行后再解析 YAML。
        let body: String = text.lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>().join("\n");
        let value: serde_yaml::Value = serde_yaml::from_str(&body).expect("overlay 不是合法 YAML");
        let entries = value.as_sequence().expect("overlay 顶层必须是序列");
        assert_eq!(entries.len(), 1, "当前只应有一条覆盖");
        let entry = &entries[0];
        assert_eq!(
            entry.get("id").and_then(|v| v.as_str()),
            Some("workspace-controller")
        );
        let cfg = entry.get("config").expect("缺 config");
        let rendered = cfg.get("documentsDirectory").and_then(|v| v.as_str()).expect("缺 documentsDirectory");
        assert_eq!(rendered, documents.to_string_lossy().as_ref());
        assert!(
            cfg.get("documentsLookupTimeoutMs").is_some(),
            "config 是整体替换，必须补齐 documentsLookupTimeoutMs"
        );
    }
}
