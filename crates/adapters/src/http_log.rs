//! HTTP 客户端（ureq）的日志：trace 级别会把整条请求 URL 打出来，企业微信机器人地址里的 key、微信接口地址里的 appsecret 和 access_token 就进了日志文件。
//! 组合根拼日志过滤时都经过 [`quiet_http_log`]。

/// 在日志过滤后面追加 `ureq=info,ureq_proto=info`。同一个目标后写的覆盖先写的，
/// 所以就算用户在过滤里点名要 `ureq=trace`，也会被压回 info
#[must_use]
pub fn quiet_http_log(directives: &str) -> String {
    const QUIET: &str = "ureq=info,ureq_proto=info";
    let directives = directives.trim().trim_end_matches(',');
    if directives.is_empty() {
        QUIET.to_string()
    } else {
        format!("{directives},{QUIET}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_quiet_ureq() {
        assert_eq!(quiet_http_log("trace"), "trace,ureq=info,ureq_proto=info");
        assert_eq!(quiet_http_log(" "), "ureq=info,ureq_proto=info");
        assert_eq!(quiet_http_log("info,"), "info,ureq=info,ureq_proto=info");
    }
}
