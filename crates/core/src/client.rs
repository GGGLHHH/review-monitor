//! 同步 HTTP 客户端：直连经营宝接口。电脑版和安卓版共用这一份（安卓经 rm-ffi 调用）。
use crate::http_reply::{HttpFailure, HttpReply};
use crate::http_request::{HttpMethod, HttpRequest};
use std::time::Duration;
use ureq::Agent;
use ureq::config::Config;

const TIMEOUT: Duration = Duration::from_secs(15);

/// 同步客户端：调用方自己保证在后台线程里用（安卓评价页在 IO 线程里调，电脑版经 `ThreadTransport`）。
/// 统一设置：15 秒总超时，4xx/5xx 不当错误
#[derive(Clone)]
pub struct Client(Agent);

impl Default for Client {
    fn default() -> Self {
        let agent = Config::builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self(agent)
    }
}

impl Client {
    /// 同步发一个请求（阻塞）。4xx/5xx 不算错误，原样带回状态码和正文。
    #[must_use]
    pub fn call(&self, request_id: &str, request: &HttpRequest) -> HttpReply {
        let outcome = match request.method {
            HttpMethod::Get => {
                let mut builder = self.0.get(&request.url);
                for header in &request.headers {
                    builder = builder.header(header.name, &header.value);
                }
                builder.call()
            }
            HttpMethod::Post => {
                let mut builder = self.0.post(&request.url);
                for header in &request.headers {
                    builder = builder.header(header.name, &header.value);
                }
                builder.send(request.body.as_deref().unwrap_or_default())
            }
        };
        match outcome {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let set_cookie: Vec<String> = response
                    .headers()
                    .get_all("set-cookie")
                    .iter()
                    .filter_map(|value| value.to_str().ok().map(String::from))
                    .collect();
                let body = response.body_mut().read_to_string().unwrap_or_default();
                tracing::debug!(
                    "直连 {} {} → {status}（{} 字节）",
                    request.method.as_str(),
                    strip_query(&request.url),
                    body.len()
                );
                HttpReply {
                    request_id: request_id.into(),
                    status: Some(status),
                    body,
                    set_cookie,
                    error: None,
                }
            }
            Err(e) => {
                tracing::warn!("直连 {} 失败: {e}", strip_query(&request.url));
                let failure = if matches!(e, ureq::Error::Timeout(_)) {
                    HttpFailure::Timeout
                } else {
                    HttpFailure::Network
                };
                HttpReply {
                    request_id: request_id.into(),
                    error: Some(failure),
                    ..HttpReply::default()
                }
            }
        }
    }
}

fn strip_query(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}
