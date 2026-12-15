//! 日志里的脱敏工具。
//!
//! 需要脱敏的东西目前只有一类：dsh 打印的访问地址带 `?token=...`。
//! 日志要能事后复盘端口与路径，但绝不能留下可用的 token —— 日志文件会长期留存，
//! 也可能被贴进 issue。

/// 去掉 URL 的查询串，只留 scheme/host/port/path。
///
/// 例：`http://127.0.0.1:43453/?token=abc` → `http://127.0.0.1:43453/?<已省略凭据>`
pub fn redact_url(url: &str) -> String {
    match url.split_once('?') {
        Some((head, query)) if !query.is_empty() => format!("{head}?<已省略凭据>"),
        Some((head, _)) => head.to_string(),
        None => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_token_query() {
        let safe = redact_url("http://127.0.0.1:43453/?token=SECRET-VALUE");
        assert!(!safe.contains("SECRET-VALUE"), "token 不能进日志");
        assert!(safe.contains("127.0.0.1:43453"), "端口要能看见，排障需要");
    }

    #[test]
    fn keeps_url_without_query() {
        assert_eq!(redact_url("http://127.0.0.1:3080/"), "http://127.0.0.1:3080/");
    }

    #[test]
    fn drops_empty_query() {
        assert_eq!(redact_url("http://127.0.0.1:3080/?"), "http://127.0.0.1:3080/");
    }

    #[test]
    fn handles_https_and_path() {
        let safe = redact_url("https://app.example/ui/?token=xyz");
        assert!(safe.starts_with("https://app.example/ui/"));
        assert!(!safe.contains("xyz"));
    }
}
