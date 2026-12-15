//! 环境体检：Node、npm、bwrap、数据根可达性，以及版本可启动性判断。

use std::process::{Command, Stdio};

use serde::Serialize;

/// 单项体检结果。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CheckItem {
    /// node | npm | bwrap | datadir
    pub key: String,
    pub ok: bool,
    /// 探测到的版本或路径。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// 失败时的说明。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// 整体体检结果。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub items: Vec<CheckItem>,
    /// 是否具备安装与启动的最低条件。
    pub ready: bool,
}

fn probe(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text.lines().next().unwrap_or("").to_string())
    }
}

/// 执行一次体检。
pub fn check(node_override: Option<&str>) -> Health {
    let mut items = Vec::new();

    let node_program = node_override.filter(|v| !v.trim().is_empty()).unwrap_or("node");
    match probe(node_program, &["--version"]) {
        Some(version) => items.push(CheckItem {
            key: "node".into(),
            ok: true,
            detail: Some(format!("{node_program} — {version}")),
            problem: None,
        }),
        None => items.push(CheckItem {
            key: "node".into(),
            ok: false,
            detail: None,
            problem: Some(format!("找不到可执行的 Node（{node_program}）。安装 Node 24.22.3 以上或 26.x。")),
        }),
    }

    match probe("npm", &["--version"]) {
        Some(version) => items.push(CheckItem {
            key: "npm".into(),
            ok: true,
            detail: Some(format!("npm {version}")),
            problem: None,
        }),
        None => items.push(CheckItem {
            key: "npm".into(),
            ok: false,
            detail: None,
            problem: Some("找不到 npm，无法安装 dsh 版本。".into()),
        }),
    }

    match probe(crate::sandbox::BWRAP, &["--version"]) {
        Some(version) => items.push(CheckItem {
            key: "bwrap".into(),
            ok: true,
            detail: Some(version),
            problem: None,
        }),
        None => items.push(CheckItem {
            key: "bwrap".into(),
            ok: false,
            detail: None,
            problem: Some("未检测到 bubblewrap，实例围栏开关将不可用（其余功能不受影响）。".into()),
        }),
    }

    match crate::dirs::ensure_root() {
        Ok(root) => {
            let writable = std::fs::metadata(&root)
                .map(|meta| !meta.permissions().readonly())
                .unwrap_or(false);
            items.push(CheckItem {
                key: "datadir".into(),
                ok: writable,
                detail: Some(root.display().to_string()),
                problem: (!writable).then(|| "数据目录不可写，请检查权限。".to_string()),
            });
        }
        Err(error) => items.push(CheckItem {
            key: "datadir".into(),
            ok: false,
            detail: None,
            problem: Some(format!("无法创建数据目录：{error}")),
        }),
    }

    let ready = items
        .iter()
        .filter(|item| item.key == "node" || item.key == "npm" || item.key == "datadir")
        .all(|item| item.ok);

    Health { items, ready }
}
