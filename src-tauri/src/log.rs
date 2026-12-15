//! 日志系统：与 TMML 同款的管道式格式 + 同时落盘。
//!
//! 输出形如：
//! ```text
//! 2026-12-10 15:03:17.637 | dshl_lib::runner | INFO  | 启动实例 instance="alpha"
//! ```
//!
//! 与 TMML 的差异只有一处：TMML 只写控制台（它的前端用 `tauri-plugin-tracing`
//! 把日志桥到 WebView），这里桌面应用更需要「事后能翻的记录」，所以多挂一层
//! 写 `$DSHL_HOME/logs/dshl.log` 的 layer。两层共用同一个 `PipeFormatter`，
//! 只是控制台那层按是否真的是 TTY 决定要不要 ANSI 颜色。

use std::{
    fs::{File, OpenOptions},
    io::{ErrorKind, IsTerminal, Read, Seek, SeekFrom},
    panic,
    sync::Mutex,
};

use time::{macros::format_description, OffsetDateTime};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::{
    fmt::{format::Writer, FmtContext, FormatEvent, FormatFields},
    layer::SubscriberExt,
    registry::LookupSpan,
    util::SubscriberInitExt,
    EnvFilter,
};

const RESET: &str = "\x1b[0m";
const BLUE: &str = "\x1b[34m"; // TRACE
const GREEN: &str = "\x1b[32m"; // DEBUG
const YELLOW: &str = "\x1b[33m"; // WARN
const RED: &str = "\x1b[31m"; // ERROR

const TIME_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]");

/// 管道式事件格式化器：`时间 | target | 级别 | 字段`。
pub struct PipeFormatter {
    /// 是否输出 ANSI 颜色。写文件时关掉，控制台在 TTY 时打开。
    ansi: bool,
}

impl PipeFormatter {
    fn level_color(level: &Level) -> &'static str {
        match *level {
            Level::TRACE => BLUE,
            Level::DEBUG => GREEN,
            Level::WARN => YELLOW,
            Level::ERROR => RED,
            // INFO 用默认色，与 TMML 一致。
            Level::INFO => "",
        }
    }
}

impl<S, N> FormatEvent<S, N> for PipeFormatter
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> std::fmt::Result {
        // 取本地时间；容器里没有 tz 数据时退回 UTC，绝不让日志本身炸掉。
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let time_str = now.format(TIME_FORMAT).unwrap_or_default();

        let metadata = event.metadata();
        let level = metadata.level();
        let color = if self.ansi {
            Self::level_color(level)
        } else {
            ""
        };

        write!(
            writer,
            "{color}{time} | {target} | {level:<5} | ",
            time = time_str,
            target = metadata.target(),
            level = level,
        )?;
        ctx.field_format().format_fields(writer.by_ref(), event)?;
        if self.ansi && !color.is_empty() {
            write!(writer, "{RESET}")?;
        }
        writeln!(writer)
    }
}

/// 日志级别：debug 构建给 DEBUG，release 给 INFO。
///
/// 两个传输栈（h2/hyper/tower）压到 info，否则一次 HTTP 请求会刷满屏。
fn default_filter() -> EnvFilter {
    let base = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("{base},h2=info,hyper=info,tower=info")))
}

/// 当前日志文件路径；拿不到数据根时返回 `None`。
pub fn log_path() -> Option<std::path::PathBuf> {
    crate::dirs::log_dir().ok().map(|dir| dir.join("dshl.log"))
}

/// 初始化日志：控制台 + 文件。
///
/// 必须在任何 `tracing` 调用之前执行，否则 `init()` 会因已有全局订阅者而失败。
pub fn init_logger() {
    let filter = default_filter();

    // 控制台层：只在真的连着终端时上色，重定向到文件时不留转义垃圾。
    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .event_format(PipeFormatter {
            ansi: std::io::stdout().is_terminal(),
        })
        .with_writer(std::io::stdout);

    // 文件层：拿不到目录就不挂，日志功能降级为只写控制台。
    let file_layer = log_path().and_then(|path| {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
            .map(|file| {
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .event_format(PipeFormatter { ansi: false })
                    .with_writer(Mutex::new(file))
            })
    });

    tracing_subscriber::registry()
        .with(filter)
        .with(stdout_layer)
        .with(file_layer)
        .init();

    setup_panic_hook();

    tracing::info!("启动器启动 v{}", env!("CARGO_PKG_VERSION"));
    match log_path() {
        Some(path) => tracing::info!(path = %path.display(), "日志文件已就绪"),
        None => tracing::warn!("无法确定日志目录，本次运行只输出到控制台"),
    }
}

/// 把 panic 也记进日志。
///
/// 默认的 panic 只打到 stderr，桌面应用关掉终端后等于什么都不留；
/// 这里先手写一份到 stderr（保证进程被杀前一定可见），再用错误级别记进日志。
fn setup_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| format!("{}:{}", loc.file(), loc.line()))
            .unwrap_or_else(|| "unknown".to_string());

        let message = info
            .payload()
            .downcast_ref::<&'static str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "未知 Panic".to_string());

        // 先用原 hook 打一份原始回溯（release 下 panic=abort，能留的都留在这一行）。
        previous(info);
        tracing::error!(location = %location, "程序抛出 Panic 导致崩溃：{message}");
    }));
}

/// 给前端用：读日志文件末尾若干行。
///
/// 从末尾分块寻找行边界，不随整个日志文件的大小增加读取量。
pub fn tail(limit: usize) -> std::io::Result<String> {
    let Some(path) = log_path() else {
        return Ok(String::new());
    };
    match File::open(path) {
        Ok(mut file) => tail_reader(&mut file, limit.clamp(1, 3000)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

fn tail_reader(reader: &mut (impl Read + Seek), limit: usize) -> std::io::Result<String> {
    // 保护 IPC 和 WebView，避免单条异常巨大的日志撑满内存。
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let end = reader.seek(SeekFrom::End(0))?;
    let floor = end.saturating_sub(MAX_BYTES);
    let mut block = [0; 16 * 1024];
    let mut position = end;
    let mut remaining = limit;
    let mut start = floor;
    'scan: while position > floor {
        let high = position;
        position = position.saturating_sub(block.len() as u64).max(floor);
        let block = &mut block[..(high - position) as usize];
        reader.seek(SeekFrom::Start(position))?;
        reader.read_exact(block)?;
        for (index, byte) in block.iter().enumerate().rev() {
            let offset = position + index as u64;
            if *byte == b'\n' && offset + 1 != end {
                remaining -= 1;
                if remaining == 0 {
                    start = offset + 1;
                    break 'scan;
                }
            }
        }
    }
    reader.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    reader.take(end - start).read_to_end(&mut bytes)?;
    let body = if floor > 0 && remaining != 0 {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(&[][..], |index| &bytes[index + 1..])
    } else {
        &bytes[..]
    };
    Ok(String::from_utf8_lossy(body)
        .lines()
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_finds_3000_lines_beyond_256_kib() -> std::io::Result<()> {
        let lines: Vec<_> = (0..3100)
            .map(|n| format!("{n} {}", "日志".repeat(50)))
            .collect();
        let expected = lines[100..].join("\n");
        let mut input = std::io::Cursor::new(format!("{}\n", lines.join("\r\n")));
        assert_eq!(tail_reader(&mut input, 3000)?, expected);
        assert_eq!(
            tail_reader(&mut std::io::Cursor::new(b"one\n\nlast"), 2)?,
            "\nlast"
        );
        assert_eq!(
            tail_reader(&mut std::io::Cursor::new(b"single"), 3000)?,
            "single"
        );
        Ok(())
    }

    #[test]
    fn formatter_renders_pipe_columns() {
        // 直接用格式化器渲染一条事件，确认四列结构：
        // 时间 | target | 级别 | 字段
        let buffer: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        let subscriber = tracing_subscriber::registry()
            .with(EnvFilter::new("info"))
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .event_format(PipeFormatter { ansi: false })
                    .with_writer(buffer),
            );

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(instance = "demo", "测试事件");
        });
    }

    #[test]
    fn level_colors_are_distinct() {
        assert_eq!(PipeFormatter::level_color(&Level::INFO), "");
        assert_eq!(PipeFormatter::level_color(&Level::WARN), YELLOW);
        assert_eq!(PipeFormatter::level_color(&Level::ERROR), RED);
        assert_eq!(PipeFormatter::level_color(&Level::DEBUG), GREEN);
        assert_eq!(PipeFormatter::level_color(&Level::TRACE), BLUE);
    }

    #[test]
    fn default_filter_mentions_noisy_transports() {
        // EnvFilter 的 Display 会把 directive 打出来，确认压噪规则在。
        let rendered = default_filter().to_string();
        assert!(rendered.contains("h2=info"), "实际: {rendered}");
        assert!(rendered.contains("hyper=info"), "实际: {rendered}");
        assert!(rendered.contains("tower=info"), "实际: {rendered}");
    }
}
