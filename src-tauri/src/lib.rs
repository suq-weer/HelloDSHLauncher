//! 启动器库入口：注册模块与 Tauri 命令面。

pub mod commands;
pub mod catalog;
pub mod credentials_sync;
pub mod discovery;
pub mod model_specs;
pub mod dirs;
pub mod health;
pub mod instance;
mod instance_config_files;
mod instance_records;
pub mod log;
pub mod overlays;
mod plugins;
pub mod providers;
pub mod redact;
pub mod registry;
pub mod runner;
pub mod sandbox;
pub mod theme;
pub mod versions;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            // 订阅系统强调色：先同步一次，再持续监听变更。
            theme::spawn_system_accent_watcher(_app.handle().clone());
            // 启动时把环境基线记进日志：出问题时要能一眼看到「当时是什么条件」。
            match dirs::ensure_root() {
                Ok(root) => tracing::info!(
                    data_root = %root.display(),
                    dsh_home_env = ?std::env::var("DSHL_HOME").ok(),
                    "数据根就绪"
                ),
                Err(error) => tracing::error!("数据根不可用：{error}"),
            }

            match registry::load() {
                Ok(state) => tracing::info!(
                    versions = state.versions.len(),
                    instances = state.instances.len(),
                    registry = %state.settings.registry,
                    "注册表已加载"
                ),
                Err(error) => tracing::error!("注册表加载失败：{error}"),
            }

            let bwrap = sandbox::available();
            if bwrap {
                tracing::info!("bubblewrap 可用，实例围栏开关可用");
            } else {
                tracing::warn!("未检测到 bubblewrap，实例围栏开关将不可用");
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            theme::get_system_color,
            commands::get_versions_view,
            commands::list_available_versions,
            commands::install_version,
            commands::remove_version,
            commands::list_instances,
            commands::get_instance,
            commands::list_instance_plugins,
            commands::read_instance_plugin,
            commands::read_instance_plugin_image,
            commands::set_instance_plugin_enabled,
            commands::list_instance_configs,
            commands::read_instance_config,
            commands::save_instance_config,
            commands::list_instance_conversations,
            commands::read_instance_conversation,
            commands::list_instance_workspaces,
            commands::create_instance,
            commands::update_instance,
            commands::delete_instance,
            commands::launch_instance,
            commands::stop_instance,
            commands::stop_session,
            commands::list_running_sessions,
            commands::get_shared_view,
            commands::set_providers,
            commands::list_providers,
            commands::save_provider,
            commands::delete_provider,
            commands::set_provider_key,
            commands::provider_key_configured,
            commands::discover_provider_models,
            commands::refresh_shared_login,
            commands::get_settings,
            commands::set_settings,
            commands::check_health,
            commands::check_sandbox,
            commands::read_log,
            commands::log_path,
            commands::open_path,
            commands::open_url,
        ])
        .build(tauri::generate_context!())
        .expect("初始化 Tauri 框架失败");

    result.run(|_app, event| {
        // 退出时结束所有 dsh 会话，避免留下孤儿进程。
        if matches!(
            event,
            tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. }
        ) {
            let running = runner::running().len();
            if running > 0 {
                tracing::info!(count = running, "退出前结束仍在运行的实例");
            }
            runner::kill_all();
            tracing::info!("启动器退出");
        }
    });
}
