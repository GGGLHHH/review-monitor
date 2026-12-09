//! 要发给经营宝的接口请求（哪个接口、带什么请求体），由 [`Call::to_http`] 拼成带登录 cookie 的 HTTP 请求。
use super::http_request::{HttpHeader, HttpMethod, HttpRequest};
use super::request_body::poll_list_body;
use super::site::{BASE, FALLBACK_UA, REFERER};
use rm_core::monitoring::{Credentials, SourceRequest};
use rm_core::reviews::Platform;

/// 要发的接口请求。轮询只用只读的三种；Reply 是评价页里用户亲手点「发送」才发的写操作
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Whoami,
    Pois,
    List {
        platform: Platform,
        body: String,
    },
    /// 回复评价（body 由 [`reply_body`](super::request_body::reply_body) 生成）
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
            header("Cookie", cookie_header(credentials)),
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

/// 浏览器形式的 Cookie 头：`a=1; b=2`（按名字排序）
fn cookie_header(credentials: &Credentials) -> String {
    let pairs: Vec<String> = credentials
        .cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join("; ")
}

impl From<&SourceRequest> for Call {
    /// 轮询的请求换成接口：登录 → 「我是谁」，门店 → 门店列表，评价 → 该平台的列表接口
    fn from(request: &SourceRequest) -> Self {
        match request {
            SourceRequest::CheckLogin => Call::Whoami,
            SourceRequest::ListStores => Call::Pois,
            SourceRequest::ListReviews {
                platform,
                store,
                window,
                page,
            } => Call::List {
                platform: *platform,
                body: poll_list_body(store, *window, *page),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::reviews::TimeRange;

    #[test]
    fn requests_carry_credentials() {
        let credentials =
            Credentials::from_header("com.sankuai.meishi.fe.kdb-bsid=abc; _lxsdk=1", "UA/1");
        let pois = Call::Pois.to_http(&credentials, 1234);
        assert_eq!(pois.method, HttpMethod::Get);
        assert_eq!(
            pois.url,
            format!("{BASE}/emis/gw/rpc/TFeedbackListNewService/getCityPoiListSimple?_tm=1234")
        );
        assert_eq!(
            pois.header("Cookie"),
            Some("_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc")
        );
        assert_eq!(pois.header("User-Agent"), Some("UA/1"));
        assert_eq!(pois.header("Referer"), Some(REFERER));
        assert_eq!(pois.header("Content-Type"), None);
        let list = Call::List {
            platform: Platform::Meituan,
            body: "{}".into(),
        }
        .to_http(&credentials, 1234);
        assert_eq!(list.method, HttpMethod::Post);
        assert!(list.url.contains("queryMTFeedbackPCNew?_tm="));
        assert_eq!(list.header("Content-Type"), Some("application/json"));
        assert_eq!(list.header("Origin"), Some(BASE));
        assert_eq!(list.body.as_deref(), Some("{}"));
        let anonymous = Call::Whoami.to_http(&Credentials::from_header("a=1", ""), 0);
        assert!(anonymous.url.contains("getUserInfo"));
        assert_eq!(
            anonymous.header("User-Agent"),
            Some(FALLBACK_UA),
            "还没拿到网页的 UA 就用兜底值"
        );
    }

    #[test]
    fn cookie_header_joins_pairs() {
        let credentials = Credentials::from_header(
            " com.sankuai.meishi.fe.kdb-bsid=abc=; _lxsdk=1 ;bad; =x",
            "UA/1",
        );
        assert_eq!(
            cookie_header(&credentials),
            "_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc=",
            "按名字排序，值里的 = 保留"
        );
        assert_eq!(cookie_header(&Credentials::default()), "");
    }

    #[test]
    fn source_requests_map_to_calls() {
        assert_eq!(Call::from(&SourceRequest::CheckLogin), Call::Whoami);
        assert_eq!(Call::from(&SourceRequest::ListStores), Call::Pois);
        let request = SourceRequest::ListReviews {
            platform: Platform::Dianping,
            store: "7".to_string().into(),
            window: TimeRange::ALL,
            page: 2,
        };
        let Call::List { platform, body } = Call::from(&request) else {
            panic!("评价列表要发列表接口");
        };
        assert_eq!(platform, Platform::Dianping);
        assert!(body.contains("\"pageNo\":2") && body.contains("\"poiId\":\"7\""));
    }
}
