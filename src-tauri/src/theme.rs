//! Read and subscribe to the actual desktop accent color.

use futures_util::StreamExt;
use system_theme::{SystemTheme, ThemeColor};
use tauri::{AppHandle, Emitter};

pub const SYSTEM_ACCENT_CHANGED_EVENT: &str = "system-accent-changed";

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
pub async fn get_system_color() -> Result<String, String> {
    let theme = SystemTheme::new().map_err(|error| format!("读取系统主题失败: {error}"))?;
    theme
        .get_accent()
        .map(color_to_hex)
        .map_err(|error| format!("读取系统强调色失败: {error}"))
}

/// Call once from Tauri setup. Keep SystemTheme alive for native notifications.
pub fn spawn_system_accent_watcher(app: AppHandle) {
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
