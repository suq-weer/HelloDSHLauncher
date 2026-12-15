//! 启动器数据根与各子目录。
//!
//! 数据根与 DSH 自己的 `~/.dsh` 完全分开：启动器不往 DSH 的 home 里写任何东西，
//! 每个实例的 `DSH_HOME` 落到本数据根下的 `instances/<id>/home`。
//!
//! 目录布局：
//!
//! ```text
//! <root>/
//!   launcher.json          注册表与全局设置
//!   versions/<ver>/        每个 dsh 版本一份独立安装（npm --prefix）
//!   instances/<id>/
//!     instance.json        实例元数据
//!     home/                该实例的 DSH_HOME
//!     workspace/           默认工作目录
//!     pnpm-home/           实例内 pnpm 的 HOME / store / cache（沙箱可写）
//!     launcher.patch.yml   每次启动必传的 overlay
//!   shared/
//!     .credentials.yaml    账号登录态（只共享账号记录）
//!     providers.patch.yml  模型提供商
//!   logs/
//!   trash/                 删除的实例先移到这里
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use directories::ProjectDirs;

const APP_QUALIFIER: &str = "top";
const APP_ORGANIZATION: &str = "xiaosu";
const APP_NAME: &str = "hdshl";

/// 环境变量覆盖数据根，便于测试与多套安装共存。
const HOME_ENV: &str = "DSHL_HOME";

fn project() -> Result<ProjectDirs> {
    ProjectDirs::from(APP_QUALIFIER, APP_ORGANIZATION, APP_NAME)
        .context("无法确定系统项目目录")
}

/// 启动器数据根。`DSHL_HOME` 优先，否则用系统数据目录。
pub fn root() -> Result<PathBuf> {
    if let Some(explicit) = std::env::var_os(HOME_ENV) {
        let path = PathBuf::from(explicit);
        if !path.as_os_str().is_empty() {
            return Ok(path);
        }
    }
    Ok(project()?.data_dir().to_path_buf())
}

/// 确保数据根存在并返回。
pub fn ensure_root() -> Result<PathBuf> {
    let root = root()?;
    fs::create_dir_all(&root)?;
    Ok(root)
}

pub fn versions() -> Result<PathBuf> {
    let dir = ensure_root()?.join("versions");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn instances() -> Result<PathBuf> {
    let dir = ensure_root()?.join("instances");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn shared() -> Result<PathBuf> {
    let dir = ensure_root()?.join("shared");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn trash() -> Result<PathBuf> {
    let dir = ensure_root()?.join("trash");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn log_dir() -> Result<PathBuf> {
    let dir = ensure_root()?.join("logs");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// 注册表文件。
pub fn registry_file() -> Result<PathBuf> {
    Ok(ensure_root()?.join("launcher.json"))
}

/// 共享账号凭据文件（只存账号记录，见 credentials_sync 模块）。
pub fn shared_credentials() -> Result<PathBuf> {
    Ok(shared()?.join(".credentials.yaml"))
}

/// 共享模型提供商 patch。
pub fn shared_providers_patch() -> Result<PathBuf> {
    Ok(shared()?.join("providers.patch.yml"))
}

/// 某个版本的安装目录。
pub fn version_dir(version: &str) -> Result<PathBuf> {
    Ok(versions()?.join(version))
}

/// 某个实例的目录。
pub fn instance_dir(id: &str) -> Result<PathBuf> {
    Ok(instances()?.join(id))
}

/// 某个实例的 DSH_HOME。
pub fn instance_home(id: &str) -> Result<PathBuf> {
    Ok(instance_dir(id)?.join("home"))
}

/// 某个实例的默认工作目录。
pub fn instance_workspace(id: &str) -> Result<PathBuf> {
    Ok(instance_dir(id)?.join("workspace"))
}

/// 实例内 pnpm 的私有 home。
///
/// 插件安装走 dsh 的 plugin manager → pnpm，后者默认把 store / cache / state 写到宿主
/// `$HOME`（`~/.local/share/pnpm`、`~/.cache/pnpm` 等）。沙箱下这些路径落在只读视图里，
/// 安装会失败；把 HOME 及 XDG_* 指到这里，并把本目录加入 bwrap 可写白名单即可。
/// 同时作为默认工作区 `documentsDirectory` 的锚点：默认工作区会在此下创建
/// `deepseek-harness/default-workspace`，位于实例目录内、沙箱可写。
pub fn instance_pnpm_home(id: &str) -> Result<PathBuf> {
    Ok(instance_dir(id)?.join("pnpm-home"))
}

/// 默认工作区的 documentsDirectory 锚点（位于实例目录内、随沙箱可写）。
pub fn instance_documents(id: &str) -> Result<PathBuf> {
    Ok(instance_dir(id)?.join("documents"))
}

/// 某个实例必传的 overlay patch。
pub fn instance_patch(id: &str) -> Result<PathBuf> {
    Ok(instance_dir(id)?.join("launcher.patch.yml"))
}

/// 目标路径是否位于某个基准目录内（挡路径穿越）。
pub fn is_within(base: &Path, target: &Path) -> bool {
    match (base.canonicalize(), target.canonicalize()) {
        (Ok(base), Ok(target)) => target.starts_with(&base),
        _ => false,
    }
}
