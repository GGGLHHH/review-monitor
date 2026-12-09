//! [`HttpClient`](super::http_client::HttpClient) 发一个请求的结果。
use serde_json::Value;

/// 请求没拿到 HTTP 响应的原因
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpFailure {
    Timeout,
    Network,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HttpReply {
    pub status: Option<u16>,
    pub body: String,
    /// 响应里的 Set-Cookie（原样），解析成 [`CookieUpdate`](rm_core::monitoring::CookieUpdate) 交回 Poller
    pub set_cookie: Vec<String>,
    /// 有它时 status、body 无意义
    pub error: Option<HttpFailure>,
}

impl HttpReply {
    /// 接口说「没登录」：401，或正文里 status/code 是 303、401
    #[must_use]
    pub fn is_login_lost(&self) -> bool {
        if self.status == Some(401) {
            return true;
        }
        let Ok(value): Result<Value, _> = serde_json::from_str(&self.body) else {
            return false;
        };
        ["status", "code"].iter().any(|key| {
            value
                .get(*key)
                .and_then(Value::as_i64)
                .is_some_and(|code| code == 303 || code == 401)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u16, body: &str) -> HttpReply {
        HttpReply {
            status: Some(status),
            body: body.into(),
            ..HttpReply::default()
        }
    }

    #[test]
    fn login_lost_detection() {
        assert!(reply(401, "").is_login_lost());
        assert!(reply(200, r#"{"status":303,"message":"您尚未登录"}"#).is_login_lost());
        assert!(!reply(200, r#"{"data":{"data":{"total":0}}}"#).is_login_lost());
        assert!(!reply(403, "<html>").is_login_lost());
    }
}
