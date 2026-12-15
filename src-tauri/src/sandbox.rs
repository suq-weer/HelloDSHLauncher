//! bwrap 整进程围栏：把 dsh 进程关进只允许必要目录可写的沙箱。
//!
//! 用 `--ro-bind / /` 打底保证可读，再把实例自己的 home、workspace 和共享目录 bind 成可写。
//! 要清楚它的边界：**挡的是写，不是读**。别的文件仍可读；读隔离不在本模块范围。

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

/// bwrap 可执行文件名。
pub const BWRAP: &str = "bwrap";

/// 探测 bwrap 是否可用（存在且能跑一个最小命令）。
pub fn available() -> bool {
    let Ok(output) = std::process::Command::new(BWRAP)
        .args(["--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev", "--proc", "/proc", "--", "true"])
        .output()
    else {
        tracing::debug!("未找到 bwrap 可执行文件");
        return false;
    };
    if output.status.success() {
        true
    } else {
        tracing::warn!(
            code = ?output.status.code(),
            stderr = %String::from_utf8_lossy(&output.stderr).trim(),
            "bwrap 存在但自检失败"
        );
        false
    }
}

/// 拼装 bwrap 参数。
///
/// 可写目录：实例 home、实例 workspace、共享目录（登录态回写需要）。
/// 工作目录设为实例 workspace。
pub fn build_argv(
    writable: &[PathBuf],
    cwd: &Path,
    env: &[(String, String)],
    program: &Path,
    program_args: &[String],
) -> Result<Vec<String>> {
    let mut argv: Vec<String> = Vec::new();
    argv.push(BWRAP.to_string());
    // 基础只读视图
    for flag in ["--ro-bind", "/", "/"] {
        argv.push(flag.to_string());
    }
    for flag in ["--dev-bind", "/dev", "/dev"] {
        argv.push(flag.to_string());
    }
    for flag in ["--proc", "/proc"] {
        argv.push(flag.to_string());
    }
    // 独立的 tmpfs：临时文件不会漏到宿主的 /tmp
    argv.push("--tmpfs".to_string());
    argv.push("/tmp".to_string());

    let mut seen = std::collections::BTreeSet::new();
    let mut bound: Vec<String> = Vec::new();
    for dir in writable {
        if !dir.exists() {
            continue;
        }
        let canonical = dir
            .canonicalize()
            .map_err(|error| anyhow::anyhow!("围栏目录不可解析 {}: {error}", dir.display()))?;
        // 根目录不给可写，否则整个文件系统都可写，围栏就没有意义。
        if canonical == Path::new("/") {
            bail!("不能把根目录设为可写");
        }
        let key = canonical.to_string_lossy().to_string();
        if !seen.insert(key.clone()) {
            continue;
        }
        argv.push("--bind".to_string());
        argv.push(key.clone());
        argv.push(key.clone());
        bound.push(key);
    }
    tracing::debug!(writable = ?bound, cwd = %cwd.display(), "围栏可写目录");

    if !cwd.exists() {
        bail!("工作目录不存在：{}", cwd.display());
    }
    argv.push("--chdir".to_string());
    argv.push(cwd.to_string_lossy().to_string());

    for flag in ["--die-with-parent", "--unshare-pid", "--unshare-uts", "--unshare-ipc"] {
        argv.push(flag.to_string());
    }

    for (key, value) in env {
        argv.push("--setenv".to_string());
        argv.push(key.clone());
        argv.push(value.clone());
    }

    argv.push("--".to_string());
    argv.push(program.to_string_lossy().to_string());
    argv.extend(program_args.iter().cloned());
    Ok(argv)
}

/// 围栏不可用时给用户的说明。
pub fn unavailable_reason() -> &'static str {
    "未检测到可用的 bubblewrap，无法启用围栏。请先安装 bwrap（多数发行版的 bubblewrap 包），或关闭该实例的围栏开关。"
}
