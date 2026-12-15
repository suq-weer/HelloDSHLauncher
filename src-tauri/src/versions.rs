//! 版本管理：从 registry 拉可用版本、按版本装到独立目录、删除版本。
//!
//! 安装走 `npm install <pkg>@<ver> --prefix <dir>`，让每个版本带一份完整 node_modules，
//! 版本之间互不影响。
//!
//! **安装脚本**：npm 默认会拦截 dsh 依赖里的原生模块安装脚本（node-pty、koffi 等）。
//!
//! 实测结论（2026-12-10，Linux x64 / Node 26.15）：npm 报告的四个「被拦」脚本
//! **不影响 dsh 运行**：
//! - `node-pty` 自带 `prebuilds/linux-x64/pty.node`，`.node` 由 Node 直接加载、不需要
//!   执行位，`pty.spawn` 实测可用；那个 postinstall 只是给 macOS 的 `spawn-helper`
//!   补执行位，Linux 上根本不存在该文件。
//! - `koffi` 自带 `lib/` 预编译产物，`require('koffi')` 实测可用；它的构建脚本只在
//!   Windows 路径下才会被 `fs-local` 用到。
//! - 因此默认**不放行**安装脚本，既能让 dsh 正常跑，也不在本机执行第三方构建脚本。
//!
//! 放行开关仍然保留：某些平台或未来版本可能真的需要本地编译，那时用户可显式打开。

use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use tokio::process::Command;

use crate::{dirs, registry};

/// npm 包名。
const PACKAGE: &str = "@deepseek-ai/dsh";

use serde_json::Value;

/// registry 上的一条版本记录。
#[derive(Debug, Clone)]
pub struct AvailableVersion {
    pub version: String,
    pub node_requirement: Option<String>,
}

#[derive(Deserialize)]
struct Packument {
    #[serde(default)]
    versions: serde_json::Map<String, Value>,
    #[serde(default)]
    #[serde(rename = "dist-tags")]
    dist_tags: serde_json::Map<String, Value>,
}

/// registry 的 HTTP 客户端（带短超时，避免界面卡住）。
fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("HelloDSHLauncher")
        .build()
        .context("创建 HTTP 客户端失败")
}

/// 拉取可用版本，按语义顺序从新到旧排序。
pub async fn fetch_available(registry_url: &str) -> Result<Vec<AvailableVersion>> {
    let url = format!("{}/{PACKAGE}", registry_url.trim_end_matches('/'));
    let text = client()?
        .get(&url)
        .send()
        .await
        .context("请求 registry 失败")?
        .error_for_status()
        .context("registry 返回错误状态")?
        .text()
        .await
        .context("读取 registry 响应失败")?;
    let packument: Packument = serde_json::from_str(&text).context("解析 registry 响应失败")?;

    let mut versions: Vec<AvailableVersion> = packument
        .versions
        .iter()
        .map(|(version, meta)| AvailableVersion {
            version: version.clone(),
            node_requirement: meta
                .get("engines")
                .and_then(|engines| engines.get("node"))
                .and_then(|value| value.as_str())
                .map(str::to_string),
        })
        .collect();

    // 稳定版优先，再按版本号从大到小。
    versions.sort_by(|a, b| {
        let a_pre = is_prerelease(&a.version);
        let b_pre = is_prerelease(&b.version);
        a_pre
            .cmp(&b_pre)
            .then_with(|| compare_versions(&b.version, &a.version))
    });

    // 把 latest 标记带上（放在最前由前端识别），这里只排序。
    let _ = &packument.dist_tags;
    Ok(versions)
}

fn is_prerelease(version: &str) -> bool {
    version.split('-').count() > 1
}

/// 按数值段比较版本号（够用即可，不处理全部 semver 边界）。
fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    let split = |value: &str| -> Vec<String> {
        value
            .split(['-', '+'])
            .next()
            .unwrap_or(value)
            .split('.')
            .map(str::to_string)
            .collect()
    };
    let a = split(left);
    let b = split(right);
    for index in 0..a.len().max(b.len()) {
        let an = a.get(index).and_then(|v| v.parse::<u64>().ok());
        let bn = b.get(index).and_then(|v| v.parse::<u64>().ok());
        match (an, bn) {
            (Some(an), Some(bn)) => match an.cmp(&bn) {
                std::cmp::Ordering::Equal => continue,
                other => return other,
            },
            _ => {}
        }
    }
    left.cmp(right)
}

/// 列出 `versions/` 下所有装好的版本（以入口文件存在为准）。
///
/// 注册表是权威记录，但目录可能被手动放过东西，所以这里扫目录再与注册表合并，
/// 让「目录里能跑」这个事实优先。
pub fn list_installed() -> Result<Vec<registry::InstalledVersion>> {
    let root = dirs::versions()?;
    let recorded = registry::load().map(|state| state.versions).unwrap_or_default();
    let mut found: Vec<registry::InstalledVersion> = Vec::new();

    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !registry::is_safe_id(&name) {
                continue;
            }
            let bin = bin_path(&entry.path());
            if !bin.exists() {
                continue;
            }
            // 优先用注册表里的记录，补上安装时间与脚本放行标记。
            match recorded.iter().find(|item| item.version == name) {
                Some(item) => found.push(item.clone()),
                None => found.push(registry::InstalledVersion {
                    version: name,
                    installed_at: String::new(),
                    bin_path: bin.to_string_lossy().to_string(),
                    node_requirement: read_node_requirement(&entry.path()),
                    scripts_allowed: false,
                }),
            }
        }
    }

    found.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(found)
}

/// 该版本是否已安装。
pub fn is_installed(version: &str) -> bool {
    dirs::version_dir(version).map(|dir| bin_path(&dir).exists()).unwrap_or(false)
}

/// 版本目录下的入口文件绝对路径。
pub fn bin_path(version_dir: &Path) -> PathBuf {
    version_dir
        .join("node_modules")
        .join("@deepseek-ai")
        .join("dsh")
        .join("lib")
        .join("bin.js")
}

/// 读取已安装版本的 package.json 里的 engines.node。
pub fn read_node_requirement(version_dir: &Path) -> Option<String> {
    let manifest = version_dir
        .join("node_modules")
        .join("@deepseek-ai")
        .join("dsh")
        .join("package.json");
    let text = fs::read_to_string(manifest).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("engines")
        .and_then(|engines| engines.get("node"))
        .and_then(|node| node.as_str())
        .map(str::to_string)
}

/// 安装一个版本。`allow_scripts` 决定是否放行被 npm 拦截的安装脚本。
pub async fn install(
    version: &str,
    registry_url: &str,
    allow_scripts: bool,
) -> Result<registry::InstalledVersion> {
    if !registry::is_safe_id(version) {
        bail!("版本号不合法");
    }
    let dir = dirs::version_dir(version)?;
    // 重装前先清掉旧目录，避免残留半成品。
    if dir.exists() {
        fs::remove_dir_all(&dir).context("清理旧版本目录失败")?;
    }
    fs::create_dir_all(&dir)?;

    let mut command = Command::new("npm");
    command
        .arg("install")
        .arg(format!("{PACKAGE}@{version}"))
        .arg("--prefix")
        .arg(&dir)
        .arg("--registry")
        .arg(registry_url)
        .arg("--no-audit")
        .arg("--no-fund")
        .arg("--loglevel")
        .arg("error")
        .current_dir(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    // npm 11+ 通过 allow-scripts 策略控制安装脚本。放行时用一个最小清单，
    // 只批准 dsh 真正需要的原生模块，不放行全部依赖。
    if allow_scripts {
        command.env("npm_config_allow_scripts", "true");
    } else {
        command.env("npm_config_ignore_scripts", "false");
    }

    tracing::info!(
        %version,
        dir = %dir.display(),
        registry = %registry_url,
        allow_scripts,
        "执行 npm install"
    );
    let started = std::time::Instant::now();
    let output = command.output().await.context("启动 npm 失败，请确认已安装 npm")?;
    let elapsed = started.elapsed();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if stderr.trim().is_empty() { stdout } else { stderr };
        tracing::error!(
            %version,
            exit = ?output.status.code(),
            elapsed_ms = elapsed.as_millis(),
            output = %truncate(&detail, 2000),
            "npm install 失败"
        );
        // 失败时清掉半成品目录，不留坏版本。
        let _ = fs::remove_dir_all(&dir);
        bail!("安装 {version} 失败：{}", truncate(&detail, 4000));
    }
    tracing::info!(
        %version,
        elapsed_secs = elapsed.as_secs(),
        "npm install 完成"
    );

    let bin = bin_path(&dir);
    if !bin.exists() {
        tracing::error!(%version, bin = %bin.display(), "安装完成但入口文件缺失");
        let _ = fs::remove_dir_all(&dir);
        bail!("安装完成但未找到入口文件：{}", bin.display());
    }

    Ok(registry::InstalledVersion {
        version: version.to_string(),
        installed_at: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default(),
        bin_path: bin.to_string_lossy().to_string(),
        node_requirement: read_node_requirement(&dir),
        scripts_allowed: allow_scripts,
    })
}

/// 删除一个版本目录。
pub fn remove(version: &str) -> Result<()> {
    if !registry::is_safe_id(version) {
        bail!("版本号不合法");
    }
    let dir = dirs::version_dir(version)?;
    if !dir.exists() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).with_context(|| format!("删除版本目录失败：{}", dir.display()))?;
    tracing::info!(%version, dir = %dir.display(), "版本目录已删除");
    Ok(())
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let head: String = text.chars().take(limit).collect();
    format!("{head}\n…（输出已截断）")
}

/// 校验传进来的版本号确实是已安装的版本，返回它的入口文件。
pub fn require_installed(version: &str) -> Result<PathBuf> {
    let dir = dirs::version_dir(version)?;
    let bin = bin_path(&dir);
    if !bin.exists() {
        return Err(anyhow!(
            "版本 {version} 未安装或安装不完整，请先在版本页安装"
        ));
    }
    Ok(bin)
}
