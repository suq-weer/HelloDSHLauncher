//! 读取实例 profile 自己安装的 Harness 插件包，并保存该 profile 的 bundle 选择。

use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

const MANIFEST_LIMIT: u64 = 2 * 1024 * 1024;
const DOCUMENT_LIMIT: u64 = 256 * 1024;
const IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
const IMAGE_PATH_LIMIT: usize = 1024;
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
pub struct InstalledPlugin {
    name: String,
    version: Option<String>,
    enabled: bool,
    title: Option<String>,
    description: Option<String>,
}

#[derive(Serialize)]
pub struct PluginDetail {
    document: Option<String>,
    repository: Option<String>,
    homepage: Option<String>,
    license: Option<String>,
}

#[derive(Deserialize)]
struct ProfileManifest {
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    #[serde(default)]
    dsh: Value,
}

fn profile_dir(home: &Path, profile: &str) -> Result<PathBuf> {
    ensure!(
        !profile.is_empty()
            && !profile.contains(['/', '\\', ':', '\0'])
            && !matches!(profile, "." | ".." | "node_modules"),
        "无效的 DSH profile 名称"
    );
    Ok(home.join("profiles").join(profile))
}

pub fn list_installed(home: &Path, profile: &str) -> Result<Vec<InstalledPlugin>> {
    let dir = profile_dir(home, profile)?;
    let Some(manifest) = read_manifest::<ProfileManifest>(home, &dir)? else {
        return Ok(Vec::new());
    };
    let selected = manifest
        .dsh
        .pointer("/profile/bundles")
        .and_then(Value::as_array);
    let mut plugins = Vec::new();
    // DSH PluginManager 从 profile 的直接依赖识别实例安装项，
    // 并通过包清单里的 dsh.bundle.patch 判断是否为 bundle。
    for name in manifest.dependencies.into_keys() {
        if !valid_package_name(&name) {
            continue;
        }
        let Some((package_dir, package)) = installed_bundle(home, &dir, &name)? else {
            continue;
        };
        let meta = locale_meta(&package_dir);
        let version = text(package.get("version"));
        let enabled = selected.is_some_and(|bundles| {
            bundles
                .iter()
                .any(|bundle| bundle.as_str() == Some(name.as_str()))
        });
        plugins.push(InstalledPlugin {
            name,
            version,
            enabled,
            title: localized(&meta, "title"),
            description: localized(&meta, "description")
                .or_else(|| text(package.get("description"))),
        });
    }
    Ok(plugins)
}

fn text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn installed_bundle(home: &Path, dir: &Path, name: &str) -> Result<Option<(PathBuf, Value)>> {
    ensure!(valid_package_name(name), "无效的插件包名");
    let package_dir = dir.join("node_modules").join(name);
    let Some(manifest) = read_manifest::<Value>(home, &package_dir)? else {
        return Ok(None);
    };
    if manifest.pointer("/dsh/bundle/patch").is_none() {
        return Ok(None);
    }
    let root = package_dir.canonicalize()?;
    ensure!(
        root.starts_with(home.canonicalize()?),
        "插件目录不在该实例的 DSH_HOME 内"
    );
    Ok(Some((root, manifest)))
}

fn required_bundle(
    home: &Path,
    dir: &Path,
    name: &str,
    dependencies: &Value,
) -> Result<(PathBuf, Value)> {
    ensure!(
        dependencies.get(name).and_then(Value::as_str).is_some(),
        "该实例未安装此插件"
    );
    installed_bundle(home, dir, name)?.context("该实例未安装此 DSH 插件包")
}

fn locale_meta(root: &Path) -> Vec<Value> {
    let region = ["locale/zh-cn.json", "locale/zh-CN.json"]
        .into_iter()
        .find_map(|path| read_locale(root, path));
    region
        .into_iter()
        .chain(
            ["locale/zh.json", "locale/en.json"]
                .into_iter()
                .filter_map(|path| read_locale(root, path)),
        )
        .collect()
}

fn read_locale(root: &Path, path: &str) -> Option<Value> {
    let bytes = read_local(root, path, DOCUMENT_LIMIT).ok()??;
    let mut locale: Value = serde_json::from_slice(&bytes).ok()?;
    Some(locale.get_mut("meta")?.take())
}

fn localized(locales: &[Value], key: &str) -> Option<String> {
    locales.iter().find_map(|meta| text(meta.get(key)))
}

fn read_local(root: &Path, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    ensure!(
        !path.contains(['\\', ':', '\0'])
            && path.split('/').all(|part| !matches!(part, "" | "." | "..")),
        "介绍文件路径必须位于插件包内"
    );
    let canonical = match root.join(path).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(canonical.starts_with(root), "介绍文件不在插件包内");
    read_bounded(&canonical, limit).map(Some)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "文件不是普通文件或超过大小限制"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "文件超过大小限制");
    Ok(bytes)
}

pub fn detail(home: &Path, profile: &str, name: &str) -> Result<PluginDetail> {
    let dir = profile_dir(home, profile)?;
    let manifest = read_manifest::<Value>(home, &dir)?.context("未找到实例 profile 清单")?;
    let (root, package) = required_bundle(home, &dir, name, &manifest["dependencies"])?;
    let meta = locale_meta(&root);
    let document = selected_document(&root, &meta).map(|(_, bytes)| bytes);
    let repository = package.get("repository");
    Ok(PluginDetail {
        document: document
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|value| {
                let trimmed = value.trim_start_matches('\u{feff}').trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }),
        repository: text(repository).or_else(|| text(repository.and_then(|r| r.get("url")))),
        homepage: text(package.get("homepage")),
        license: text(package.get("license")),
    })
}

/// 复现 detail() 的文档选择顺序，并返回该文档在插件包内的原始相对路径。
/// 图片解析必须以这里选中的那一份文档为基准，而不是硬编码 README 或 DETAIL。
fn selected_document(root: &Path, meta: &[Value]) -> Option<(String, Vec<u8>)> {
    if let Some(path) = localized(meta, "detail") {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".markdown") {
            if let Some(bytes) = read_local(root, &path, DOCUMENT_LIMIT).ok().flatten() {
                return Some((path, bytes));
            }
        }
    }
    for path in ["README.md", "README.markdown", "README", "readme.md"] {
        if let Some(bytes) = read_local(root, path, DOCUMENT_LIMIT).ok().flatten() {
            return Some((path.to_owned(), bytes));
        }
    }
    None
}

/// 图片扩展名决定固定的 data URL MIME；绝不按内容嗅探，也不返回原始 SVG/HTML。
fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => return None,
    })
}

/// 把 Markdown 图片路径解析为相对于当前选中文档所在目录的路径。
/// 只接受相对路径；拒绝 scheme、绝对路径、反斜杠、控制字符、query/hash，
/// 允许不越出插件包根的 `../`。
fn resolve_document_relative(
    root: &Path,
    document: &str,
    requested: &str,
) -> Result<(PathBuf, &'static str)> {
    ensure!(
        !requested.is_empty()
            && requested.len() <= IMAGE_PATH_LIMIT
            && !requested.chars().any(|ch| ch.is_control())
            && !requested.contains(['\\', ':', '?', '#', '\0'])
            && !requested.starts_with('/'),
        "无效的插件图片路径"
    );
    ensure!(
        !document.contains(['\\', ':', '\0'])
            && !document.starts_with('/')
            && document
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..")),
        "无效的介绍文档路径"
    );
    let mut components: Vec<&str> = document.split('/').collect();
    components.pop();
    for segment in requested.split('/') {
        ensure!(!segment.is_empty(), "无效的插件图片路径");
        match segment {
            "." => {}
            ".." => {
                ensure!(!components.is_empty(), "插件图片路径超出插件包");
                components.pop();
            }
            _ => {
                ensure!(
                    !segment.chars().any(|ch| ch.is_control())
                        && !segment.contains(['\\', ':', '?', '#', '\0']),
                    "无效的插件图片路径"
                );
                components.push(segment);
            }
        }
    }
    ensure!(!components.is_empty(), "无效的插件图片路径");
    let relative = components.join("/");
    let relative_mime = image_mime(Path::new(&relative)).context("不支持的插件图片类型")?;
    // 先校验逻辑路径，再 canonicalize 防符号链接逃逸。
    let candidate = root.join(&relative);
    let canonical = match candidate.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok((PathBuf::new(), relative_mime));
        }
        Err(error) => return Err(error.into()),
    };
    ensure!(canonical.starts_with(root), "插件图片不在插件包内");
    let canonical_mime = image_mime(&canonical).context("插件图片实际文件类型不受支持")?;
    ensure!(canonical_mime == relative_mime, "插件图片类型与路径不一致");
    Ok((canonical, canonical_mime))
}

/// 读取选中插件文档内引用的图片，返回 data URL；文件缺失返回 None，
/// 路径不合法、越界或超过大小限制返回错误。
pub fn image_data(
    home: &Path,
    profile: &str,
    name: &str,
    requested: &str,
) -> Result<Option<String>> {
    let dir = profile_dir(home, profile)?;
    let manifest = read_manifest::<Value>(home, &dir)?.context("未找到实例 profile 清单")?;
    let (root, _) = required_bundle(home, &dir, name, &manifest["dependencies"])?;
    let meta = locale_meta(&root);
    let Some((document, _)) = selected_document(&root, &meta) else {
        return Ok(None);
    };
    let (canonical, mime) = resolve_document_relative(&root, &document, requested)?;
    if canonical.as_os_str().is_empty() {
        return Ok(None);
    }
    let bytes = read_bounded(&canonical, IMAGE_LIMIT)?;
    Ok(Some(format!(
        "data:{mime};base64,{}",
        base64_encode(&bytes)
    )))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = chunk.get(1).copied().unwrap_or(0) as u32;
        let third = chunk.get(2).copied().unwrap_or(0) as u32;
        let packed = (first << 16) | (second << 8) | third;
        out.push(TABLE[((packed >> 18) & 63) as usize] as char);
        out.push(TABLE[((packed >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((packed >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(packed & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn set_enabled(home: &Path, profile: &str, name: &str, enabled: bool) -> Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let dir = profile_dir(home, profile)?;
    let path = dir.join("package.json");
    let canonical_home = home.canonicalize()?;
    ensure!(
        path.canonicalize()?
            == canonical_home
                .join("profiles")
                .join(profile)
                .join("package.json"),
        "实例 profile 清单不可重定向"
    );
    for entry in [home.join("profiles"), dir.clone(), path.clone()] {
        ensure!(
            !fs::symlink_metadata(entry)?.file_type().is_symlink(),
            "实例 profile 清单路径不可使用符号链接"
        );
    }
    let original = read_bounded(&path, MANIFEST_LIMIT)?;
    let mut manifest: Value =
        serde_json::from_slice(&original).context("解析实例 profile 清单失败")?;
    required_bundle(home, &dir, name, &manifest["dependencies"])?;

    let current = manifest.pointer("/dsh/profile/bundles");
    if let Some(current) = current {
        ensure!(current.is_array(), "实例 profile 的 bundles 不是列表");
    }
    let mut bundles = current
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let present = bundles.iter().any(|bundle| bundle.as_str() == Some(name));
    if present == enabled {
        return Ok(());
    }
    if enabled {
        bundles.push(Value::String(name.to_owned()));
    } else {
        bundles.retain(|bundle| bundle.as_str() != Some(name));
    }
    let root = manifest.as_object_mut().context("实例清单不是对象")?;
    let dsh = root
        .entry("dsh")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("清单的 dsh 不是对象")?;
    let profile = dsh
        .entry("profile")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("清单的 dsh.profile 不是对象")?;
    profile.insert("bundles".to_owned(), Value::Array(bundles));

    let temporary = dir.join(format!(".dshl-plugin-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, &manifest)?;
        file.write_all(b"\n")?;
        file.set_permissions(fs::metadata(&path)?.permissions())?;
        file.sync_all()?;
        drop(file);
        ensure!(
            read_bounded(&path, MANIFEST_LIMIT)? == original,
            "实例清单已被其他操作修改，请刷新后重试"
        );
        fs::rename(&temporary, &path).context("无法保存实例插件状态")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn read_manifest<T: DeserializeOwned>(home: &Path, dir: &Path) -> Result<Option<T>> {
    let path = dir.join("package.json");
    let canonical = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("无法定位插件清单"),
    };
    ensure!(
        canonical.starts_with(home.canonicalize()?),
        "插件清单不在该实例的 DSH_HOME 内"
    );
    let bytes = read_bounded(&canonical, MANIFEST_LIMIT)
        .with_context(|| format!("读取插件清单失败（{}）", path.display()))?;
    serde_json::from_slice(&bytes)
        .with_context(|| format!("解析插件清单失败（{}）", path.display()))
        .map(Some)
}

fn valid_package_name(name: &str) -> bool {
    fn valid_part(part: &str) -> bool {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte))
    }

    match name.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, package)| valid_part(scope) && valid_part(package)),
        None => valid_part(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_installed_profile_bundles_only() -> Result<()> {
        let home = std::env::temp_dir().join(format!("dshl-plugins-{}", uuid::Uuid::new_v4()));
        let result = (|| -> Result<_> {
            let profile = home.join("profiles/web");
            let write = |dir: &Path, manifest: Value| -> Result<()> {
                fs::create_dir_all(dir)?;
                fs::write(dir.join("package.json"), serde_json::to_vec(&manifest)?)?;
                Ok(())
            };
            write(
                &profile,
                json!({
                    "dependencies": {
                        "@example/chat": "^1.0.0", "disabled": "latest", "missing": "latest",
                        "helper": "latest"
                    },
                    "dsh": { "profile": { "bundles": ["@example/chat", "@deepseek-ai/dsh-base"] } }
                }),
            )?;
            let modules = profile.join("node_modules");
            let bundle =
                json!({ "version": "1.2.3", "dsh": { "bundle": { "patch": "./patch.yml" } } });
            for name in ["@example/chat", "disabled", "transitive"] {
                write(&modules.join(name), bundle.clone())?;
            }
            write(&modules.join("helper"), json!({ "version": "1.0.0" }))?;
            let installed = list_installed(&home, "web")?;
            let other_instance = list_installed(&home.join("other"), "web")?;
            fs::write(profile.join("package.json"), b"{")?;
            Ok((
                installed,
                other_instance,
                list_installed(&home, "web").is_err(),
            ))
        })();
        fs::remove_dir_all(&home)?;
        let (installed, other_instance, broken_manifest) = result?;
        assert_eq!(
            serde_json::to_value(installed)?,
            json!([
                { "name": "@example/chat", "version": "1.2.3", "enabled": true, "title": null, "description": null },
                { "name": "disabled", "version": "1.2.3", "enabled": false, "title": null, "description": null }
            ])
        );
        assert!(other_instance.is_empty());
        assert!(broken_manifest);
        Ok(())
    }

    #[test]
    fn toggles_only_selected_profile_and_reads_package_metadata() -> Result<()> {
        let temp = std::env::temp_dir().join(format!("dshl-plugin-write-{}", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let home = temp.join("target/home");
            let profile = home.join("profiles/web");
            let other = temp.join("other/home/profiles/web");
            let alternate = home.join("profiles/default");
            let package = profile.join("node_modules/example");
            fs::create_dir_all(package.join("locale"))?;
            let original = json!({
                "dependencies": { "example": "^1" },
                "dsh": { "profile": { "bundles": ["base", "existing"], "extra": 3 } },
                "custom": true
            });
            let bytes = serde_json::to_vec(&original)?;
            for dir in [&profile, &other, &alternate] {
                fs::create_dir_all(dir)?;
                fs::write(dir.join("package.json"), &bytes)?;
            }
            fs::write(
                package.join("package.json"),
                serde_json::to_vec(&json!({
                    "version": "1.1.0", "description": "Fallback", "dsh": { "bundle": { "patch": "patch.yml" } },
                    "repository": { "url": "git+https://example.com/project.git" }, "license": "MIT"
                }))?,
            )?;
            fs::write(
                package.join("locale/zh-CN.json"),
                serde_json::to_vec(&json!({
                    "meta": { "title": "示例", "description": "中文简介", "detail": "intro.md" }
                }))?,
            )?;
            fs::write(package.join("intro.md"), "# 详细介绍")?;
            assert_eq!(
                detail(&home, "web", "example")?.document.as_deref(),
                Some("# 详细介绍")
            );
            assert_eq!(
                detail(&home, "web", "example")?.repository.as_deref(),
                Some("git+https://example.com/project.git")
            );
            assert_eq!(
                list_installed(&home, "web")?[0].description.as_deref(),
                Some("中文简介")
            );

            let read = || -> Result<Value> {
                Ok(serde_json::from_slice(&fs::read(
                    profile.join("package.json"),
                )?)?)
            };
            set_enabled(&home, "web", "example", true)?;
            set_enabled(&home, "web", "example", true)?;
            let mut expected = original.clone();
            expected["dsh"]["profile"]["bundles"] = json!(["base", "existing", "example"]);
            assert_eq!(read()?, expected);
            assert!(list_installed(&home, "web")?[0].enabled);
            set_enabled(&home, "web", "example", false)?;
            assert_eq!(read()?, original);
            assert!(set_enabled(&home, "web", "not-installed", true).is_err());
            assert_eq!(fs::read(other.join("package.json"))?, bytes);
            assert_eq!(fs::read(alternate.join("package.json"))?, bytes);

            #[cfg(unix)]
            {
                use std::os::unix::fs::symlink;
                symlink(other.join("package.json"), package.join("outside.md"))?;
                assert!(
                    read_local(&package.canonicalize()?, "outside.md", DOCUMENT_LIMIT).is_err()
                );
                assert!(
                    read_local(&package.canonicalize()?, "../outside.md", DOCUMENT_LIMIT).is_err()
                );
                fs::remove_file(profile.join("package.json"))?;
                symlink(other.join("package.json"), profile.join("package.json"))?;
                assert!(set_enabled(&home, "web", "example", true).is_err());
                assert_eq!(fs::read(other.join("package.json"))?, bytes);
            }
            Ok(())
        })();
        fs::remove_dir_all(&temp)?;
        result
    }

    #[test]
    fn reads_document_relative_images_with_fixed_mime() -> Result<()> {
        let home = std::env::temp_dir().join(format!("dshl-plugin-image-{}", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let profile = home.join("profiles/web");
            let package = profile.join("node_modules/example");
            fs::create_dir_all(package.join("docs/images"))?;
            fs::create_dir_all(package.join("locale"))?;
            fs::write(
                profile.join("package.json"),
                serde_json::to_vec(&json!({ "dependencies": { "example": "^1" } }))?,
            )?;
            fs::write(
                package.join("package.json"),
                serde_json::to_vec(&json!({
                    "dsh": { "bundle": { "patch": "patch.yml" } },
                    "version": "1.0.0"
                }))?,
            )?;
            fs::write(
                package.join("locale/zh-CN.json"),
                serde_json::to_vec(&json!({ "meta": { "detail": "docs/detail.md" } }))?,
            )?;
            fs::write(
                package.join("docs/detail.md"),
                "# Detail\n![logo](images/logo.png)",
            )?;
            fs::write(package.join("README.md"), "# Readme")?;
            fs::write(package.join("docs/images/logo.png"), b"PNGDATA")?;
            fs::write(package.join("root.png"), b"ROOTPNG")?;
            fs::write(package.join("docs/images/icon.SVG"), b"<svg/>")?;
            fs::write(package.join("docs/images/note.txt"), b"not image")?;
            fs::write(package.join("outside.png"), b"OUTSIDE")?;

            // 选中 DETAIL 时，图片以 DETAIL 所在目录为基准解析。
            assert_eq!(
                image_data(&home, "web", "example", "images/logo.png")?.as_deref(),
                Some("data:image/png;base64,UE5HREFUQQ==")
            );
            // `../` 只要仍在插件包内就允许。
            assert_eq!(
                image_data(&home, "web", "example", "../root.png")?.as_deref(),
                Some("data:image/png;base64,Uk9PVFBORw==")
            );
            assert_eq!(
                image_data(&home, "web", "example", "./images/icon.SVG")?.as_deref(),
                Some("data:image/svg+xml;base64,PHN2Zy8+")
            );
            // 缺失文件返回 None，而不是错误。
            assert!(image_data(&home, "web", "example", "images/missing.png")?.is_none());

            // 越界、绝对路径、scheme、query/hash、控制字符、非图片都被拒绝。
            for bad in [
                "../../outside.png",
                "images/../../../outside.png",
                "/etc/passwd",
                "https://example.com/a.png",
                "data:image/png;base64,AAAA",
                "images/logo.png?raw=1",
                "images/logo.png#frag",
                "images\\logo.png",
                "images/logo.png\u{0000}",
                "images/logo\u{0007}.png",
                "images/note.txt",
                "",
                "images//logo.png",
                "images/./../../../outside.png",
            ] {
                assert!(
                    image_data(&home, "web", "example", bad).is_err(),
                    "应拒绝路径 {bad:?}"
                );
            }

            // 超过 5MiB 被拒绝。
            fs::write(
                package.join("docs/images/big.png"),
                vec![0u8; 5 * 1024 * 1024 + 1],
            )?;
            assert!(image_data(&home, "web", "example", "images/big.png").is_err());

            // 非 bundle 或未安装插件被拒绝。
            assert!(image_data(&home, "web", "nope", "images/logo.png").is_err());
            Ok(())
        })();
        fs::remove_dir_all(&home)?;
        result
    }

    #[test]
    fn image_variants_and_readme_fallback() -> Result<()> {
        let home =
            std::env::temp_dir().join(format!("dshl-plugin-image-readme-{}", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let profile = home.join("profiles/web");
            let package = profile.join("node_modules/readme-only");
            fs::create_dir_all(package.join("assets"))?;
            fs::write(
                profile.join("package.json"),
                serde_json::to_vec(&json!({ "dependencies": { "readme-only": "^1" } }))?,
            )?;
            fs::write(
                package.join("package.json"),
                serde_json::to_vec(&json!({ "dsh": { "bundle": { "patch": "patch.yml" } } }))?,
            )?;
            fs::write(package.join("README.md"), "# Readme\n![a](assets/a.png)")?;
            for (file, mime, content) in [
                ("assets/a.png", "image/png", b"a".as_slice()),
                ("assets/b.jpg", "image/jpeg", b"b".as_slice()),
                ("assets/c.jpeg", "image/jpeg", b"c".as_slice()),
                ("assets/d.gif", "image/gif", b"d".as_slice()),
                ("assets/e.webp", "image/webp", b"e".as_slice()),
                ("assets/f.svg", "image/svg+xml", b"f".as_slice()),
            ] {
                fs::write(package.join(file), content)?;
                let data = image_data(&home, "web", "readme-only", file)?.expect("图片应可读");
                assert!(
                    data.starts_with(&format!("data:{mime};base64,")),
                    "{file}: {data}"
                );
                assert!(!data.contains("<svg"), "SVG 只能以 base64 data URL 返回");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::symlink;
                let outside = home.join("outside.png");
                fs::write(&outside, b"secret")?;
                symlink(&outside, package.join("assets/link.png"))?;
                assert!(image_data(&home, "web", "readme-only", "assets/link.png").is_err());
                symlink(&outside, package.join("assets/link.png.bak"))?;
                // 目录逃逸同样被 canonicalize 拦下。
                symlink(&home, package.join("assets/dir"))?;
                symlink(home.join("outside.png"), package.join("assets/dir/out.png")).ok();
                assert!(image_data(&home, "web", "readme-only", "assets/dir/out.png").is_err());
            }
            Ok(())
        })();
        fs::remove_dir_all(&home)?;
        result
    }
}
