//! Read and subscribe to the actual desktop accent color.

#[cfg(not(target_os = "macos"))]
use futures_util::StreamExt;
use system_theme::{SystemTheme, ThemeColor};
use tauri::{AppHandle, Emitter};

pub const SYSTEM_ACCENT_CHANGED_EVENT: &str = "system-accent-changed";

#[cfg(target_os = "macos")]
struct MacosAccentState {
    theme: Option<SystemTheme>,
    last_color: Option<String>,
}

#[cfg(target_os = "macos")]
thread_local! {
    static MACOS_ACCENT: std::cell::RefCell<MacosAccentState> =
        const { std::cell::RefCell::new(MacosAccentState { theme: None, last_color: None }) };
}

fn color_to_hex(color: ThemeColor) -> String {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.red),
        channel(color.green),
        channel(color.blue)
    )
}

/// Unavailable desktop settings are an error, so the frontend can use its fallback.
#[tauri::command]
pub async fn get_system_color(app: AppHandle) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        // SystemTheme holds AppKit objects and must be created/read on the main thread.
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(macos_accent_on_main_thread());
        })
        .map_err(|error| format!("调度系统主题读取失败: {error}"))?;
        rx.await
            .map_err(|error| format!("系统主题读取已取消: {error}"))?
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        let theme = SystemTheme::new().map_err(|error| format!("读取系统主题失败: {error}"))?;
        theme
            .get_accent()
            .map(color_to_hex)
            .map_err(|error| format!("读取系统强调色失败: {error}"))
    }
}

/// Call once from Tauri setup. Keep SystemTheme alive for native notifications.
pub fn spawn_system_accent_watcher(app: AppHandle) {
    #[cfg(target_os = "macos")]
    {
        spawn_macos_watcher(app);
    }

    #[cfg(not(target_os = "macos"))]
    tauri::async_runtime::spawn(async move {
        let theme = match SystemTheme::new() {
            Ok(theme) => theme,
            Err(error) => {
                tracing::warn!(%error, "系统主题监听不可用，使用默认强调色");
                return;
            }
        };
        let mut last_color = None;
        let mut changes = Box::pin(theme.subscribe());
        loop {
            match theme.get_accent() {
                Ok(color) => {
                    let hex = color_to_hex(color);
                    if last_color.as_ref() != Some(&hex) {
                        if let Err(error) = app.emit(SYSTEM_ACCENT_CHANGED_EVENT, &hex) {
                            tracing::warn!(%error, "广播系统强调色失败");
                        } else {
                            last_color = Some(hex);
                        }
                    }
                }
                Err(error) => {
                    // A transient desktop-service failure must not erase a valid color.
                    tracing::debug!(%error, "系统强调色不可用，保持当前强调色");
                }
            }
            if changes.next().await.is_none() {
                break;
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn spawn_macos_watcher(app: AppHandle) {
    // macOS 的 SystemTheme 持有 AppKit 对象，只能在主线程创建和访问。
    // 把对象留在主线程的线程局部存储里，后台线程只负责定时调度读取。
    if let Err(error) = macos_accent_on_main_thread() {
        tracing::warn!(%error, "系统主题监听不可用，使用默认强调色");
        return;
    }

    // setup 本身就在主线程，先同步发送一次当前强调色。
    let initial_app = app.clone();
    if app
        .run_on_main_thread(move || emit_macos_accent(&initial_app))
        .is_err()
    {
        return;
    }

    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let event_app = app.clone();
        if app
            .run_on_main_thread(move || emit_macos_accent(&event_app))
            .is_err()
        {
            break;
        }
    });
}

#[cfg(target_os = "macos")]
fn macos_accent_on_main_thread() -> Result<String, String> {
    MACOS_ACCENT.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.theme.is_none() {
            state.theme =
                Some(SystemTheme::new().map_err(|error| format!("读取系统主题失败: {error}"))?);
        }
        state
            .theme
            .as_ref()
            .expect("主题对象已初始化")
            .get_accent()
            .map(color_to_hex)
            .map_err(|error| format!("读取系统强调色失败: {error}"))
    })
}

#[cfg(target_os = "macos")]
fn emit_macos_accent(app: &AppHandle) {
    let hex = match macos_accent_on_main_thread() {
        Ok(hex) => hex,
        Err(error) => {
            tracing::debug!(%error, "系统强调色不可用，保持当前强调色");
            return;
        }
    };
    let changed = MACOS_ACCENT.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.last_color.as_ref() == Some(&hex) {
            false
        } else {
            state.last_color = Some(hex.clone());
            true
        }
    });
    if changed {
        if let Err(error) = app.emit(SYSTEM_ACCENT_CHANGED_EVENT, &hex) {
            tracing::warn!(%error, "广播系统强调色失败");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_rgb_and_clamps_desktop_components() {
        assert_eq!(color_to_hex(ThemeColor::from_rgb8(74, 146, 203)), "#4a92cb");
        assert_eq!(
            color_to_hex(ThemeColor {
                red: 2.0,
                green: -1.0,
                blue: 0.5
            }),
            "#ff0080"
        );
    }
}
