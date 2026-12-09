//! 要发给经营宝的接口请求（业务层面），由 [`Call::to_http`] 拼成带登录 cookie 的 HTTP 请求。
use crate::credentials::Credentials;
use crate::http_request::{HttpHeader, HttpMethod, HttpRequest};
use crate::platform::Platform;
use crate::site::{BASE, FALLBACK_UA, REFERER};

/// 要发的接口请求。轮询只用只读的三种；Reply 是评价页里用户亲手点「发送」才发的写操作
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Whoami,
    Pois,
    List {
        platform: Platform,
        body: String,
    },
    /// 回复评价（body 由 `reply::reply_body` 生成）
    Reply {
        body: String,
    },
}

impl Call {
    /// 拼成 HTTP 请求。`_tm` 和页面里的请求一样带毫秒时间戳。
    #[must_use]
    pub fn to_http(&self, credentials: &Credentials, now_ms: i64) -> HttpRequest {
        let (method, path, body) = match self {
            Call::Whoami => (HttpMethod::Get, "/emis/gw/account/biz/getUserInfo", None),
            Call::Pois => (
                HttpMethod::Get,
                "/emis/gw/rpc/TFeedbackListNewService/getCityPoiListSimple",
                None,
            ),
            Call::List { platform, body } => {
                let service = match platform {
                    Platform::Meituan => {
                        "/emis/gw/rpc/TFeedbackListNewService/queryMTFeedbackPCNew"
                    }
                    Platform::Dianping => {
                        "/emis/gw/rpc/TFeedbackListNewService/queryDPFeedbackPCNew"
                    }
                };
                (HttpMethod::Post, service, Some(body.clone()))
            }
            Call::Reply { body } => (
                HttpMethod::Post,
                "/emis/gw/rpc/TFeedbackListNewService/followReplyPCNew",
                Some(body.clone()),
            ),
        };
        let user_agent = if credentials.user_agent.is_empty() {
            FALLBACK_UA.to_string()
        } else {
            credentials.user_agent.clone()
        };
        let header = |name, value: String| HttpHeader { name, value };
        let mut headers = vec![
            header("Cookie", credentials.header()),
            header("User-Agent", user_agent),
            header("Referer", REFERER.to_string()),
            header("Accept", "application/json, text/plain, */*".to_string()),
        ];
        if body.is_some() {
            headers.push(header("Content-Type", "application/json".to_string()));
            headers.push(header("Origin", BASE.to_string()));
        }
        HttpRequest {
            method,
            url: format!("{BASE}{path}?_tm={now_ms}"),
            headers,
            body,
        }
    }
}
