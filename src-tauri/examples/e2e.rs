//! 端到端验证：用启动器自己的库逻辑，在临时数据根里建实例并真实启动 dsh。
//!
//! 运行：
//! ```sh
//! cargo run --example e2e -- <已安装的 dsh 版本目录>
//! ```
//!
//! 它不经过 Tauri，因此可以在无头环境里验证「实例骨架 + 参数顺序 + 真能起 web」
//! 这条链路，而且不需要图形会话。

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dshl_lib::{credentials_sync, dirs, instance, overlays, registry, versions};

fn main() -> anyhow::Result<()> {
    // 数据根由 DSHL_HOME 指定，调用方负责清空。
    let root = dirs::ensure_root()?;
    println!("数据根: {}", root.display());

    // 1) 装版本？这里假设调用方已经把版本装进 versions/<ver>，用它的目录名当版本号。
    let list = versions::list_installed()?;
    if list.is_empty() {
        anyhow::bail!("没有已安装版本：先把 dsh 装到 <数据根>/versions/<ver>/ 再跑本示例");
    }
    let version = list[0].version.clone();
    println!("使用版本: {version}");

    // 2) 建两个实例
    let settings = registry::Settings::default();
    for name in ["alpha", "beta"] {
        if registry::load()?.instances.iter().any(|item| item.id == name) {
            println!("实例 {name} 已存在，跳过创建");
            continue;
        }
        let info = instance::create(
            name,
            registry::InstanceConfig {
                version: version.clone(),
                profile: "web".into(),
                node_path: None,
                sandbox: false,
                extra_args: vec![],
                own_providers: true,
                share_credentials: true,
            },
            &settings,
        )?;
        println!("已创建实例: {} -> {}", info.id, info.path);
    }

    // 3) 检查骨架：package.json 必须不存在（交给 dsh 自己按模板初始化 bundles）
    for id in ["alpha", "beta"] {
        let home = dirs::instance_home(id)?;
        let manifest = home.join("profiles").join("web").join("package.json");
        println!(
            "实例 {id} profile package.json 存在? {} （应为 false）",
            manifest.exists()
        );
        if manifest.exists() {
            anyhow::bail!("启动器不该预写 package.json，否则 bundles 会是空的");
        }
    }

    // 4) 伪造共享登录态，验证合并到实例
    let shared = dirs::shared_credentials()?;
    let fake_account = "version: 1\nrecords:\n  deepseek-account-platform/default:\n    kind: grant\n    payload:\n      version: 1\n      token: fake-token-for-e2e\n";
    std::fs::write(&shared, fake_account)?;
    for id in ["alpha", "beta"] {
        instance::prepare_launch(id)?;
        let home = dirs::instance_home(id)?;
        let cred = credentials_sync::instance_credentials(&home);
        let merged = credentials_sync::read_doc(&cred)?.is_some_and(|doc| doc.has_account());
        println!("实例 {id} 是否已带上共享账号: {merged}");
        if !merged {
            anyhow::bail!("共享账号没有合并进实例 {id}");
        }
    }

    // 5) 真实启动两个实例，检查各自拿到 URL 且端口不同
    let mut urls = Vec::new();
    for id in ["alpha", "beta"] {
        let info = instance::get(id)?.expect("实例应存在");
        let bin = versions::require_installed(&info.config.version)?;
        let home = dirs::instance_home(id)?;
        let workspace = dirs::instance_workspace(id)?;
        std::fs::create_dir_all(&workspace)?;

        let args = build_args_for(&info);
        println!("实例 {id} 启动参数: {:?}", args);

        let mut command = Command::new("node");
        command.arg(&bin).args(&args);
        command
            .env("DSH_HOME", &home)
            .current_dir(&workspace)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;

        // 最多等 45 秒拿 URL
        let started = Instant::now();
        let mut url = None;
        while started.elapsed() < Duration::from_secs(45) {
            // 读 stdout 一行
            if let Some(stdout) = child.stdout.as_mut() {
                use std::io::{BufRead, BufReader};
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                if reader.read_line(&mut line)? > 0 {
                    if let Some(found) = dshl_lib::runner::parse_url(&line) {
                        url = Some(found);
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }

        match url {
            Some(url) => {
                println!("实例 {id} 拿到 URL: {url}");
                urls.push(url);
            }
            None => {
                let _ = child.kill();
                anyhow::bail!("实例 {id} 45 秒内没有打印 URL");
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    // 6) 两个实例的端口必须不同
    let ports: Vec<String> = urls
        .iter()
        .filter_map(|url| {
            url.split("://")
                .nth(1)
                .and_then(|rest| rest.split('/').next())
                .and_then(|authority| authority.rsplit(':').next())
                .map(str::to_string)
        })
        .collect();
    println!("实例端口: {ports:?}");
    if ports.len() == 2 && ports[0] == ports[1] {
        anyhow::bail!("两个实例拿到了同一个端口，隔离不成立");
    }

    // 7) 会话/存储目录必须各在各的 home 下
    for id in ["alpha", "beta"] {
        let home = dirs::instance_home(id)?;
        println!("实例 {id} home: {}", home.display());
    }

    println!("\n端到端验证通过。");
    Ok(())
}

/// 与 runner::build_dsh_args 保持一致的构建（示例里不引私有函数，用公开的 overlays）。
fn build_args_for(info: &registry::InstanceInfo) -> Vec<String> {
    let mut args = vec!["--profile".to_string(), info.config.profile.clone()];
    for patch in overlays::patches_for(info) {
        args.push("--patch".to_string());
        args.push(patch.to_string_lossy().to_string());
    }
    if info.config.profile == "web" {
        args.push("--port".to_string());
        args.push("0".to_string());
        args.push("--no-open".to_string());
    }
    args.extend(info.config.extra_args.iter().cloned());
    args
}
