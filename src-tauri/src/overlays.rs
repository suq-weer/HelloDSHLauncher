//! 启动器要追加的 patch overlay 列表。
//!
//! 顺序即优先级，后出现的覆盖前面的：
//! 1. 共享 providers —— 全实例共用的模型提供商；
//! 2. 实例自己的 overlay —— 该实例的个性化覆盖。
//!
//! 注意 DSH 的参数顺序约束：`--patch` 必须出现在 profile 名之后、app 参数之前，
//! 由 `runner::build_dsh_args` 统一保证。

use std::path::PathBuf;

use crate::{dirs, providers, registry::InstanceInfo};

/// 该实例启动时应当追加的 overlay 文件，按应用顺序排列。
///
/// 不存在的文件会被跳过：DSH 对缺失的 overlay 会直接报错，所以这里只给确实存在的。
pub fn patches_for(info: &InstanceInfo) -> Vec<PathBuf> {
    let mut patches: Vec<PathBuf> = Vec::new();

    if !info.config.own_providers {
        if let Ok(shared) = dirs::shared_providers_patch() {
            // 空的 providers patch 依然有效（把 providers 显式置空），但只有在用户配过才追加，
            // 否则会凭空压掉实例自己的设置。
            if shared.exists() && providers::read_providers(&shared).map(|text| !text.trim().is_empty()).unwrap_or(false) {
                patches.push(shared);
            }
        }
    }

    if let Ok(instance_patch) = dirs::instance_patch(&info.id) {
        if instance_patch.exists() {
            patches.push(instance_patch);
        }
    }

    patches
}

/// 校验一组 overlay 路径都存在。
pub fn missing_files(patches: &[PathBuf]) -> Vec<PathBuf> {
    patches.iter().filter(|path| !path.exists()).cloned().collect()
}
