//! Tauri 命令层：前端能调用的全部入口。
//!
//! 命名与参数风格跟 TMML 的 `invoke` 面保持一致（camelCase），前端通过
//! `@tauri-apps/api/core` 的 `invoke` 调用。
//!
//! 每个命令都记一行日志：失败路径尤其要带原因，因为前端只拿到一条字符串，
//! 事后再想复现就得靠这里的 trace。

use serde::Serialize;
use std::path::PathBuf;
use tauri::AppHandle;

use crate::{
    credentials_sync, dirs, health, instance_config_files, instance_records, plugins,
    redact::redact_url,
    registry::{self, InstalledVersion, InstanceConfig, InstanceDraft, InstanceInfo, Settings},
    runner, sandbox, versions,
};

/// 统一的错误包装：前端拿到一条可读消息。
type CmdResult<T> = Result<T, String>;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// 版本页需要的组合数据。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionsView {
    pub installed: Vec<InstalledVersion>,
    pub data_root: String,
    pub registry: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableVersionView {
    pub version: String,
    pub node_requirement: Option<String>,
    pub installed: bool,
    pub prerelease: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceView {
    #[serde(flatten)]
    pub info: InstanceInfo,
    pub running: bool,
    pub home: String,
    pub workspace: String,
    /// 该实例绑定的版本是否已安装。
    pub version_ready: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedView {
    pub credentials_path: String,
    pub providers_path: String,
    /// 共享文件里是否已有账号登录态。
    pub logged_in: bool,
    pub providers_yaml: String,
}

/// 模型页需要的组合数据。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersView {
    pub entries: Vec<ProviderView>,
}

/// 一个提供商条目 + 它的密钥状态。界面直接渲染这个。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    #[serde(flatten)]
    pub entry: crate::providers::ProviderEntry,
    /// 引用的密钥是否已存着（不返回密钥本身）。
    pub key_configured: bool,
    /// 按 dsh 的口径，这条提供商现在能不能用。
    pub usable: bool,
}

// ── 版本 ────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_versions_view() -> CmdResult<VersionsView> {
    let state = registry::load().map_err(err)?;
    let data_root = dirs::ensure_root().map_err(err)?;
    tracing::debug!(
        installed = state.versions.len(),
        root = %data_root.display(),
        "读取版本视图"
    );
    Ok(VersionsView {
        installed: state.versions,
        data_root: data_root.display().to_string(),
        registry: state.settings.registry,
    })
}

#[tauri::command]
pub async fn list_available_versions() -> CmdResult<Vec<AvailableVersionView>> {
    let state = registry::load().map_err(err)?;
    tracing::info!(registry = %state.settings.registry, "拉取可用版本列表");
    let available = match versions::fetch_available(&state.settings.registry).await {
        Ok(list) => {
            tracing::info!(count = list.len(), "可用版本列表已获取");
            list
        }
        Err(error) => {
            tracing::error!("拉取可用版本失败：{error}");
            return Err(err(error));
        }
    };
    Ok(available
        .into_iter()
        .map(|item| AvailableVersionView {
            installed: state.versions.iter().any(|v| v.version == item.version),
            prerelease: item.version.contains('-'),
            version: item.version,
            node_requirement: item.node_requirement,
        })
        .collect())
}

#[tauri::command]
pub async fn install_version(version: String, allow_scripts: bool) -> CmdResult<InstalledVersion> {
    let state = registry::load().map_err(err)?;
    tracing::info!(%version, allow_scripts, registry = %state.settings.registry, "开始安装版本");
    let installed = match versions::install(&version, &state.settings.registry, allow_scripts).await
    {
        Ok(item) => {
            tracing::info!(%version, bin = %item.bin_path, "版本安装完成");
            item
        }
        Err(error) => {
            tracing::error!(%version, "版本安装失败：{error}");
            return Err(err(error));
        }
    };
    // 登记到注册表（同版本重装则替换）。
    let mut state = registry::load().map_err(err)?;
    state.versions.retain(|v| v.version != installed.version);
    state.versions.push(installed.clone());
    state.versions.sort_by(|a, b| b.version.cmp(&a.version));
    if let Err(error) = registry::save(&state) {
        tracing::error!(%version, "登记版本失败：{error}");
        return Err(err(error));
    }
    Ok(installed)
}

#[tauri::command]
pub fn remove_version(version: String) -> CmdResult<()> {
    let state = registry::load().map_err(err)?;
    // 有实例在用它就不给删。
    if let Some(owner) = state.instances.iter().find(|i| i.config.version == version) {
        tracing::warn!(%version, instance = %owner.name, "版本被实例占用，拒绝删除");
        return Err(format!(
            "版本 {version} 正被实例「{}」使用，请先给该实例换版本或删除实例",
            owner.name
        ));
    }
    match versions::remove(&version) {
        Ok(()) => tracing::info!(%version, "版本已删除"),
        Err(error) => {
            tracing::error!(%version, "删除版本失败：{error}");
            return Err(err(error));
        }
    }
    let mut state = registry::load().map_err(err)?;
    state.versions.retain(|v| v.version != version);
    registry::save(&state).map_err(err)?;
    Ok(())
}

// ── 实例 ────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn list_instances() -> CmdResult<Vec<InstanceView>> {
    let state = registry::load().map_err(err)?;
    let views: Vec<InstanceView> = state.instances.into_iter().map(instance_view).collect();
    tracing::trace!(count = views.len(), "读取实例列表");
    Ok(views)
}

fn instance_view(info: InstanceInfo) -> InstanceView {
    InstanceView {
        running: runner::is_running(&info.id),
        version_ready: versions::is_installed(&info.config.version),
        home: dirs::instance_home(&info.id)
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        workspace: dirs::instance_workspace(&info.id)
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        info,
    }
}

fn registered_instance(id: &str) -> CmdResult<InstanceInfo> {
    if !registry::is_safe_id(id) {
        return Err("无效的实例 ID".into());
    }
    registry::load()
        .map_err(err)?
        .instances
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "该实例不存在或已删除".into())
}

#[tauri::command]
pub fn get_instance(id: String) -> CmdResult<InstanceView> {
    registered_instance(&id).map(instance_view)
}

// 前端只传注册表 ID。任何配置或会话路径都必须由后端从该实例派生。
async fn instance_data<T: Send + 'static>(
    id: String,
    operation: impl FnOnce(PathBuf, String) -> anyhow::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let instance = registered_instance(&id)?;
        if instance.config.profile != "web" {
            return Err("实例管理目前仅支持 web profile".into());
        }
        let home = managed_instance_home(&dirs::root().map_err(err)?, &instance.id).map_err(err)?;
        operation(home, instance.config.profile).map_err(err)
    })
    .await
    .map_err(err)?
}

fn managed_instance_home(root: &std::path::Path, id: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(registry::is_safe_id(id), "无效的实例 ID");
    let mut path = root.canonicalize()?;
    for name in ["instances", id, "home"] {
        path.push(name);
        let meta = std::fs::symlink_metadata(&path)?;
        anyhow::ensure!(
            meta.is_dir() && !meta.file_type().is_symlink(),
            "实例数据目录不可使用符号链接：{}",
            path.display()
        );
    }
    anyhow::ensure!(path.canonicalize()? == path, "实例数据目录重定向到其他位置");
    Ok(path)
}

#[cfg(all(test, unix))]
#[test]
fn management_rejects_redirect_to_other_instance() -> anyhow::Result<()> {
    let root = std::env::temp_dir().join(format!("dshl-boundary-{}", uuid::Uuid::new_v4()));
    let result = (|| -> anyhow::Result<()> {
        let a = root.join("instances/a/home");
        let b = root.join("instances/b");
        std::fs::create_dir_all(&a)?;
        std::fs::create_dir_all(&b)?;
        std::os::unix::fs::symlink(&a, b.join("home"))?;
        assert_eq!(managed_instance_home(&root, "a")?, a.canonicalize()?);
        assert!(managed_instance_home(&root, "b").is_err());
        Ok(())
    })();
    std::fs::remove_dir_all(&root)?;
    result
}

#[tauri::command]
pub async fn list_instance_plugins(id: String) -> CmdResult<Vec<plugins::InstalledPlugin>> {
    instance_data(id, |home, profile| plugins::list_installed(&home, &profile)).await
}

#[tauri::command]
pub async fn read_instance_plugin(id: String, name: String) -> CmdResult<plugins::PluginDetail> {
    instance_data(id, move |home, profile| {
        plugins::detail(&home, &profile, &name)
    })
    .await
}

#[tauri::command]
pub async fn read_instance_plugin_image(
    id: String,
    name: String,
    path: String,
) -> CmdResult<Option<String>> {
    instance_data(id, move |home, profile| {
        plugins::image_data(&home, &profile, &name, &path)
    })
    .await
}

#[tauri::command]
pub async fn set_instance_plugin_enabled(id: String, name: String, enabled: bool) -> CmdResult<()> {
    instance_data(id, move |home, profile| {
        plugins::set_enabled(&home, &profile, &name, enabled)
    })
    .await
}

#[tauri::command]
pub async fn list_instance_configs(
    id: String,
) -> CmdResult<Vec<instance_config_files::ConfigFile>> {
    instance_data(id, |home, profile| {
        instance_config_files::list(&home, &profile)
    })
    .await
}

#[tauri::command]
pub async fn read_instance_config(
    id: String,
    key: String,
) -> CmdResult<instance_config_files::ConfigDocument> {
    instance_data(id, move |home, profile| {
        instance_config_files::read(&home, &profile, &key)
    })
    .await
}

#[tauri::command]
pub async fn save_instance_config(
    id: String,
    key: String,
    revision: String,
    text: String,
) -> CmdResult<instance_config_files::ConfigDocument> {
    instance_data(id, move |home, profile| {
        instance_config_files::save(&home, &profile, &key, &revision, &text)
    })
    .await
}

#[tauri::command]
pub async fn list_instance_conversations(
    id: String,
    query: String,
    offset: usize,
) -> CmdResult<instance_records::SessionPage> {
    instance_data(id, move |home, profile| {
        instance_records::sessions(&home, &profile, &query, offset)
    })
    .await
}

#[tauri::command]
pub async fn read_instance_conversation(
    id: String,
    session_id: String,
    offset: usize,
    query: String,
    kind: Option<String>,
    kinds: Option<Vec<String>>,
) -> CmdResult<instance_records::TracePage> {
    let kinds = trace_kinds(kind, kinds);
    instance_data(id, move |home, profile| {
        instance_records::conversation_with_kinds(
            &home,
            &profile,
            &session_id,
            offset,
            &query,
            &kinds,
        )
    })
    .await
}

/// 合并新旧轨迹类型筛选参数：新前端传 `kinds`（空数组表示全部），
/// 旧前端只传单个 `kind`（空字符串表示全部）。同时存在时以 `kinds` 为准。
fn trace_kinds(kind: Option<String>, kinds: Option<Vec<String>>) -> Vec<String> {
    match kinds {
        Some(kinds) => kinds,
        None => kind
            .filter(|kind| !kind.is_empty())
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod trace_kind_tests {
    use super::trace_kinds;

    #[test]
    fn resolves_legacy_single_kind_and_multi_kind_filters() {
        assert_eq!(trace_kinds(None, None), Vec::<String>::new());
        assert_eq!(trace_kinds(Some(String::new()), None), Vec::<String>::new());
        assert_eq!(trace_kinds(Some("user".into()), None), vec!["user"]);
        assert_eq!(
            trace_kinds(None, Some(vec!["user".into(), "assistant".into()])),
            vec!["user", "assistant"]
        );
        assert_eq!(trace_kinds(None, Some(Vec::new())), Vec::<String>::new());
        assert_eq!(
            trace_kinds(Some("user".into()), Some(vec!["assistant".into()])),
            vec!["assistant"],
            "同时存在时 kinds 优先，忽略旧 kind"
        );
    }
}

#[tauri::command]
pub async fn list_instance_workspaces(
    id: String,
) -> CmdResult<Vec<instance_records::WorkspaceRow>> {
    instance_data(id, |home, profile| {
        instance_records::workspaces(&home, &profile)
    })
    .await
}

#[tauri::command]
pub fn create_instance(name: String, config: InstanceDraft) -> CmdResult<InstanceInfo> {
    let state = registry::load().map_err(err)?;
    // 未显式指定的开关跟随设置里的默认值。
    let resolved = config.with_defaults(&state.settings);
    tracing::info!(
        %name,
        version = %resolved.version,
        profile = %resolved.profile,
        sandbox = resolved.sandbox,
        share_credentials = resolved.share_credentials,
        "创建实例"
    );
    match crate::instance::create(&name, resolved, &state.settings) {
        Ok(info) => {
            tracing::info!(id = %info.id, path = %info.path, "实例已创建");
            Ok(info)
        }
        Err(error) => {
            tracing::error!(%name, "创建实例失败：{error}");
            Err(err(error))
        }
    }
}

#[tauri::command]
pub fn update_instance(
    id: String,
    name: Option<String>,
    config: Option<InstanceConfig>,
) -> CmdResult<InstanceInfo> {
    tracing::info!(%id, rename = ?name, has_config = config.is_some(), "更新实例");
    match crate::instance::update(&id, name, config) {
        Ok(info) => {
            tracing::info!(%id, version = %info.config.version, "实例已更新");
            Ok(info)
        }
        Err(error) => {
            tracing::error!(%id, "更新实例失败：{error}");
            Err(err(error))
        }
    }
}

#[tauri::command]
pub fn delete_instance(id: String) -> CmdResult<()> {
    tracing::info!(%id, "删除实例");
    match crate::instance::delete(&id) {
        Ok(()) => {
            tracing::info!(%id, "实例已移入回收站");
            Ok(())
        }
        Err(error) => {
            tracing::error!(%id, "删除实例失败：{error}");
            Err(err(error))
        }
    }
}

// ── 启动 ────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn launch_instance(app: AppHandle, id: String) -> CmdResult<runner::LaunchReply> {
    let info = crate::instance::get(&id)
        .map_err(err)?
        .ok_or_else(|| format!("实例 {id} 不存在"))?;
    tracing::info!(
        instance = %info.name,
        version = %info.config.version,
        profile = %info.config.profile,
        sandbox = info.config.sandbox,
        "请求启动实例"
    );
    match runner::launch(app, info) {
        Ok(reply) => {
            tracing::info!(session_id = reply.session_id, %id, "实例会话已受理");
            Ok(reply)
        }
        Err(error) => {
            tracing::error!(%id, "启动实例失败：{error}");
            Err(err(error))
        }
    }
}

#[tauri::command]
pub fn stop_instance(id: String) -> CmdResult<()> {
    tracing::info!(%id, "请求停止实例");
    match runner::stop_instance(&id) {
        Ok(()) => Ok(()),
        Err(error) => {
            tracing::warn!(%id, "停止实例失败：{error}");
            Err(err(error))
        }
    }
}

#[tauri::command]
pub fn stop_session(session_id: u64) -> CmdResult<()> {
    tracing::info!(session_id, "请求停止会话");
    runner::stop(session_id).map_err(|error| {
        tracing::warn!(session_id, "停止会话失败：{error}");
        err(error)
    })
}

#[tauri::command]
pub fn list_running_sessions() -> CmdResult<Vec<runner::RunningSessionInfo>> {
    Ok(runner::running())
}

// ── 共享 ────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_shared_view() -> CmdResult<SharedView> {
    let credentials = dirs::shared_credentials().map_err(err)?;
    let providers = dirs::shared_providers_patch().map_err(err)?;
    let logged_in = credentials_sync::shared_has_login(&credentials);
    tracing::debug!(logged_in, "读取共享配置视图");
    Ok(SharedView {
        logged_in,
        providers_yaml: crate::instance::get_providers().map_err(err)?,
        credentials_path: credentials.display().to_string(),
        providers_path: providers.display().to_string(),
    })
}

#[tauri::command]
pub fn set_providers(providers_yaml: String) -> CmdResult<()> {
    tracing::info!(bytes = providers_yaml.len(), "保存共享模型提供商");
    match crate::instance::set_providers(&providers_yaml) {
        Ok(()) => {
            tracing::info!("共享模型提供商已保存，下次启动实例生效");
            Ok(())
        }
        Err(error) => {
            tracing::error!("保存共享模型提供商失败：{error}");
            Err(err(error))
        }
    }
}

#[tauri::command]
pub fn refresh_shared_login() -> CmdResult<bool> {
    let shared = dirs::shared_credentials().map_err(err)?;
    // 从所有实例里挑一个已有账号条目的，回写到共享文件。
    let state = registry::load().map_err(err)?;
    let mut changed = false;
    for info in state
        .instances
        .iter()
        .filter(|i| i.config.share_credentials)
    {
        match crate::instance::harvest_credentials(&info.id) {
            Ok(true) => {
                tracing::info!(instance = %info.name, "账号条目已回写到共享文件");
                changed = true;
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(instance = %info.name, "回写账号条目失败：{error}");
            }
        }
    }
    let logged_in = credentials_sync::shared_has_login(&shared);
    tracing::debug!(changed, logged_in, "刷新共享登录态");
    Ok(changed || logged_in)
}

// ── 设置与体检 ──────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_settings() -> CmdResult<Settings> {
    Ok(registry::load().map_err(err)?.settings)
}

#[tauri::command]
pub fn set_settings(settings: Settings) -> CmdResult<()> {
    tracing::info!(
        registry = %settings.registry,
        default_sandbox = settings.default_sandbox,
        default_share_credentials = settings.default_share_credentials,
        "保存设置"
    );
    let mut state = registry::load().map_err(err)?;
    state.settings = settings;
    registry::save(&state).map_err(err)
}

#[tauri::command]
pub fn check_health() -> CmdResult<health::Health> {
    let settings = registry::load().map_err(err)?.settings;
    let report = health::check(settings.node_path.as_deref());
    for item in &report.items {
        match (&item.problem, item.ok) {
            (Some(problem), _) => tracing::warn!(check = %item.key, %problem, "体检未通过项"),
            (None, true) => tracing::debug!(
                check = %item.key,
                detail = item.detail.as_deref().unwrap_or(""),
                "体检通过"
            ),
            _ => {}
        }
    }
    tracing::info!(ready = report.ready, "环境体检完成");
    Ok(report)
}

/// 探测 bwrap 是否可用（实例创建页即时反馈用）。
#[tauri::command]
pub fn check_sandbox() -> bool {
    sandbox::available()
}

// ── 日志 ────────────────────────────────────────────────────────────────────

/// 读日志文件末尾若干行，供设置页预览。
#[tauri::command]
pub fn read_log(limit: Option<usize>) -> CmdResult<String> {
    let limit = limit.unwrap_or(400);
    crate::log::tail(limit).map_err(|error| {
        tracing::error!("读取日志失败：{error}");
        err(error)
    })
}

/// 日志文件路径，供界面显示与「打开目录」按钮使用。
#[tauri::command]
pub fn log_path() -> CmdResult<String> {
    match crate::log::log_path() {
        Some(path) => Ok(path.display().to_string()),
        None => Err("无法确定日志目录".to_string()),
    }
}

// ── 系统操作 ────────────────────────────────────────────────────────────────

/// 在文件管理器里打开某个目录。
#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    tracing::debug!(%path, "打开目录");
    app.opener()
        .open_path(&path, None::<&str>)
        .map_err(|error| {
            tracing::warn!(%path, "打开目录失败：{error}");
            format!("打开目录失败：{error}")
        })
}

/// 用系统浏览器打开 URL。
///
/// URL 里带访问 token，所以只记 host 与端口，不把 token 写进日志。
#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let safe = redact_url(&url);
    tracing::info!(url = %safe, "打开实例界面");
    app.opener().open_url(&url, None::<&str>).map_err(|error| {
        tracing::warn!(url = %safe, "打开链接失败：{error}");
        format!("打开链接失败：{error}")
    })
}

// ── 模型提供商（结构化）─────────────────────────────────────────────────────

/// 读取全部提供商条目及其密钥状态。
#[tauri::command]
pub fn list_providers() -> CmdResult<ProvidersView> {
    let entries = crate::instance::get_provider_entries().map_err(err)?;
    let views = entries
        .into_iter()
        .map(|entry| {
            let key_configured = entry
                .api_key_env
                .as_deref()
                .map(crate::instance::key_ref_configured)
                .unwrap_or(false);
            let usable = crate::instance::provider_usable(&entry, key_configured);
            ProviderView {
                entry,
                key_configured,
                usable,
            }
        })
        .collect();
    Ok(ProvidersView { entries: views })
}

/// 新增或更新一个提供商。`api_key` 非空时一并写入共享密钥引用。
#[tauri::command]
pub fn save_provider(
    entry: crate::providers::ProviderEntry,
    api_key: Option<String>,
) -> CmdResult<()> {
    tracing::info!(
        provider = %entry.provider,
        reference = ?entry.api_key_env,
        has_key = api_key.as_deref().is_some_and(|value| !value.trim().is_empty()),
        // 端点地址一并记下：dsh 缺 baseURL 时会拒绝加载这个 route，
        // 光看 provider 名看不出地址有没有传过来。
        has_base_url = entry.base_url.as_deref().is_some_and(|value| !value.trim().is_empty()),
        "保存模型提供商"
    );
    if let (Some(key), Some(reference)) = (api_key.as_deref(), entry.api_key_env.as_deref()) {
        crate::instance::set_key_ref(reference, key).map_err(err)?;
    }
    match crate::instance::upsert_provider(entry) {
        Ok(()) => {
            tracing::info!("模型提供商已保存，下次启动实例生效");
            Ok(())
        }
        Err(error) => {
            tracing::error!("保存模型提供商失败：{error}");
            Err(err(error))
        }
    }
}

/// 删除一个提供商及其密钥引用。
#[tauri::command]
pub fn delete_provider(provider: String) -> CmdResult<()> {
    tracing::info!(%provider, "删除模型提供商");
    // 先取引用名，删掉配置后还能清掉它留下的密钥。
    let reference = crate::instance::get_provider_entries()
        .map_err(err)?
        .into_iter()
        .find(|entry| entry.provider == provider)
        .and_then(|entry| entry.api_key_env);
    crate::instance::remove_provider(&provider).map_err(err)?;
    if let Some(reference) = reference {
        if let Err(error) = crate::instance::set_key_ref(&reference, "") {
            tracing::warn!(%reference, "清理密钥引用失败：{error}");
        }
    }
    Ok(())
}

/// 单独写入/清除一个密钥引用（改密钥但不改提供商配置时用）。
#[tauri::command]
pub fn set_provider_key(reference: String, value: String) -> CmdResult<()> {
    tracing::info!(%reference, clearing = value.trim().is_empty(), "写入模型密钥");
    crate::instance::set_key_ref(&reference, &value).map_err(err)
}

/// 查某条密钥引用是否已配置。
#[tauri::command]
pub fn provider_key_configured(reference: String) -> CmdResult<bool> {
    Ok(crate::instance::key_ref_configured(&reference))
}

/// 从提供商接口拉取模型列表。
///
/// `apiKey` 可空：用户刚填的密钥优先；没填就读共享凭据里该引用名下的值
/// （与 dsh 原版一致——表单里输入的密钥会覆盖已存的那个）。
#[tauri::command]
pub async fn discover_provider_models(
    base_url: String,
    api: String,
    api_key_env: Option<String>,
    api_key: Option<String>,
) -> CmdResult<crate::discovery::DiscoveryResult> {
    // 用户刚输入的密钥优先；否则回落到共享凭据里的那条。
    let key = match api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(typed) => Some(typed.to_string()),
        None => api_key_env
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(crate::instance::read_key_ref),
    };

    tracing::info!(
        %base_url,
        %api,
        has_key = key.is_some(),
        "请求获取模型列表"
    );
    match crate::discovery::discover(&base_url, &api, key.as_deref()).await {
        Ok(result) => {
            tracing::info!(count = result.models.len(), url = %result.url, "模型列表获取成功");
            Ok(result)
        }
        Err(error) => {
            tracing::warn!("获取模型列表失败：{error}");
            Err(err(error))
        }
    }
}
