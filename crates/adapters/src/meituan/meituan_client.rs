//! 经营宝客户端：评价来源（轮询，每个请求一个后台线程）和评价页（阻塞调用）共用一个类型。
use super::account_json::{is_logged_in, parse_store_ids};
use super::call::Call;
use super::feedback_json::parse_feedback_page;
use super::http_client::HttpClient;
use super::http_reply::{HttpFailure, HttpReply};
use super::list_json::parse_review_page;
use super::reply_json::reply_outcome;
use super::request_body::{browse_list_body, reply_body};
use super::set_cookie::parse_set_cookie;
use chrono::{DateTime, Local};
use rm_core::browsing::{
    ConsoleReply, FeedbackPage, FeedbackQuery, MerchantConsole, ReplyContent, ReplyError,
};
use rm_core::monitoring::{
    CookieUpdate, Credentials, RequestId, ReviewSource, SourceData, SourceError, SourceReply,
    SourceRequest, StoreId, UnexpectedReason,
};
use rm_core::reviews::{Platform, ReviewKey};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

/// 经营宝客户端。
///
/// 当评价来源用时（轮询），每个请求开一个后台线程发，结果攒在通道里，宿主在主循环里经 Poller 取走；
/// 当评价页用时，在调用方的线程里同步发。
pub struct MeituanClient {
    http: HttpClient,
    sender: Sender<SourceReply>,
    /// 包一层 Mutex 只是为了 `Sync`（评价页端口要跨线程共享）；只有 drain 会锁它
    receiver: Mutex<Receiver<SourceReply>>,
}

impl Default for MeituanClient {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            http: HttpClient::default(),
            sender,
            receiver: Mutex::new(receiver),
        }
    }
}

impl ReviewSource for MeituanClient {
    fn submit(&self, id: RequestId, request: SourceRequest, credentials: &Credentials) {
        let http_request =
            Call::from(&request).to_http(credentials, Local::now().timestamp_millis());
        let http = self.http.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let reply = http.call(&http_request);
            // 接收方没了（程序在退出）就不用交了
            let _ = sender.send(SourceReply {
                id,
                outcome: interpret(&request, &reply),
                cookie_updates: cookie_updates(&reply),
            });
        });
    }

    fn drain(&self) -> Vec<SourceReply> {
        let receiver = self
            .receiver
            .lock()
            .expect("持锁时只做 try_iter，不会 panic，锁不会中毒");
        receiver.try_iter().collect()
    }
}

impl MerchantConsole for MeituanClient {
    fn query_feedback(
        &self,
        query: &FeedbackQuery,
        store: &StoreId,
        credentials: &Credentials,
    ) -> ConsoleReply<FeedbackPage, SourceError> {
        let call = Call::List {
            platform: query.platform,
            body: browse_list_body(query, store),
        };
        let reply = self
            .http
            .call(&call.to_http(credentials, Local::now().timestamp_millis()));
        ConsoleReply {
            outcome: interpret_feedback(query.platform, &reply, Local::now()),
            cookie_updates: cookie_updates(&reply),
        }
    }

    fn reply(
        &self,
        key: ReviewKey,
        content: &ReplyContent,
        credentials: &Credentials,
    ) -> ConsoleReply<(), ReplyError> {
        let call = Call::Reply {
            body: reply_body(key, content),
        };
        let reply = self
            .http
            .call(&call.to_http(credentials, Local::now().timestamp_millis()));
        ConsoleReply {
            outcome: interpret_reply(&reply),
            cookie_updates: cookie_updates(&reply),
        }
    }
}

/// 响应里续发的 cookie；解析不了的行丢掉
fn cookie_updates(reply: &HttpReply) -> Vec<CookieUpdate> {
    let now_ms = Local::now().timestamp_millis();
    reply
        .set_cookie
        .iter()
        .filter_map(|line| parse_set_cookie(line, now_ms))
        .collect()
}

/// 没拿到响应的原因
fn transport_error(reply: &HttpReply) -> Option<SourceError> {
    reply.error.map(|failure| match failure {
        HttpFailure::Timeout => SourceError::Timeout,
        HttpFailure::Network => SourceError::Network,
    })
}

fn unexpected(reason: UnexpectedReason, detail: String) -> SourceError {
    SourceError::Unexpected { reason, detail }
}

/// 轮询请求的响应 → 业务结果。判定顺序决定了行为：先网络错，再正常数据，再「没登录」，最后才是看不懂
pub(crate) fn interpret(
    request: &SourceRequest,
    reply: &HttpReply,
) -> Result<SourceData, SourceError> {
    if let Some(error) = transport_error(reply) {
        return Err(error);
    }
    let status = reply.status.unwrap_or(0);
    match request {
        SourceRequest::CheckLogin => Ok(if status == 200 && is_logged_in(&reply.body) {
            SourceData::LoggedIn
        } else {
            SourceData::LoggedOut
        }),
        SourceRequest::ListStores => {
            let stores = parse_store_ids(&reply.body);
            if status == 200 && !stores.is_empty() {
                Ok(SourceData::Stores(stores))
            } else if reply.is_login_lost() {
                Err(SourceError::LoginLost)
            } else if status != 200 {
                Err(unexpected(
                    UnexpectedReason::Status,
                    format!("门店接口返回 HTTP {status}"),
                ))
            } else {
                Err(unexpected(
                    UnexpectedReason::Shape,
                    "门店接口没有返回门店".into(),
                ))
            }
        }
        SourceRequest::ListReviews { platform, .. } => {
            // 不是 200 就不解析
            let parsed = (status == 200).then(|| parse_review_page(*platform, &reply.body));
            match parsed {
                Some(Ok(page)) => Ok(SourceData::Reviews(page)),
                _ if reply.is_login_lost() => Err(SourceError::LoginLost),
                None => Err(unexpected(
                    UnexpectedReason::Status,
                    format!("评价接口返回 HTTP {status}"),
                )),
                Some(Err(e)) => Err(unexpected(
                    UnexpectedReason::Shape,
                    format!("评价接口：{e}"),
                )),
            }
        }
    }
}

/// 评价页查询的响应 → 一页评价。now 用来决定时间要不要带年份
pub(crate) fn interpret_feedback(
    platform: Platform,
    reply: &HttpReply,
    now: DateTime<Local>,
) -> Result<FeedbackPage, SourceError> {
    if let Some(error) = transport_error(reply) {
        return Err(error);
    }
    if reply.is_login_lost() {
        return Err(SourceError::LoginLost);
    }
    let status = reply.status.unwrap_or(0);
    if status != 200 {
        return Err(unexpected(
            UnexpectedReason::Status,
            format!("经营宝返回错误（HTTP {status}）"),
        ));
    }
    parse_feedback_page(platform, &reply.body, now)
        .map_err(|e| unexpected(UnexpectedReason::Shape, e.to_string()))
}

/// 回复评价的响应 → 成败
pub(crate) fn interpret_reply(reply: &HttpReply) -> Result<(), ReplyError> {
    if let Some(error) = transport_error(reply) {
        return Err(ReplyError::Source(error));
    }
    if reply.is_login_lost() {
        return Err(ReplyError::Source(SourceError::LoginLost));
    }
    reply_outcome(reply.status, &reply.body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::reviews::TimeRange;

    const MT: &str = include_str!("../../tests/fixtures/mt_list.json");
    const WHO: &str = r#"{"user":{"id":100000001,"login":"demo_sub","bizacctid":100000001,"aclUserID":null,"userId":100000001}}"#;
    const POIS: &str =
        r#"{"data":{"data":[{"cityName":"武汉","poiList":[{"poiId":10000001,"poiName":"店"}]}]}}"#;
    const LOGIN_HTML: &str = "<!doctype html><title>登录</title>";
    const NOT_LOGGED_IN: &str = r#"{"status":303,"message":"您尚未登录"}"#;
    const BUSY: &str = r#"{"code":500,"msg":"系统繁忙"}"#;

    fn reply(status: u16, body: &str) -> HttpReply {
        HttpReply {
            status: Some(status),
            body: body.into(),
            ..HttpReply::default()
        }
    }

    fn failed(failure: HttpFailure) -> HttpReply {
        HttpReply {
            error: Some(failure),
            ..HttpReply::default()
        }
    }

    fn unexpected(reason: UnexpectedReason, detail: &str) -> SourceError {
        SourceError::Unexpected {
            reason,
            detail: detail.into(),
        }
    }

    fn list_reviews() -> SourceRequest {
        SourceRequest::ListReviews {
            platform: Platform::Meituan,
            store: StoreId::from("10000001".to_string()),
            window: TimeRange::ALL,
            page: 1,
        }
    }

    #[test]
    fn interpret_check_login() {
        let check = |reply: &HttpReply| interpret(&SourceRequest::CheckLogin, reply);
        assert_eq!(
            check(&failed(HttpFailure::Timeout)),
            Err(SourceError::Timeout)
        );
        assert_eq!(
            check(&failed(HttpFailure::Network)),
            Err(SourceError::Network)
        );
        assert_eq!(check(&reply(200, WHO)), Ok(SourceData::LoggedIn));
        assert_eq!(
            check(&reply(302, WHO)),
            Ok(SourceData::LoggedOut),
            "不是 200 不算"
        );
        assert_eq!(check(&reply(200, LOGIN_HTML)), Ok(SourceData::LoggedOut));
        assert_eq!(check(&reply(200, NOT_LOGGED_IN)), Ok(SourceData::LoggedOut));
        assert_eq!(check(&reply(401, "")), Ok(SourceData::LoggedOut));
    }

    #[test]
    fn interpret_list_stores() {
        let stores = |reply: &HttpReply| interpret(&SourceRequest::ListStores, reply);
        assert_eq!(
            stores(&failed(HttpFailure::Timeout)),
            Err(SourceError::Timeout)
        );
        assert_eq!(
            stores(&failed(HttpFailure::Network)),
            Err(SourceError::Network)
        );
        assert_eq!(
            stores(&reply(200, POIS)),
            Ok(SourceData::Stores(vec![StoreId::from(
                "10000001".to_string()
            )]))
        );
        assert_eq!(stores(&reply(401, "")), Err(SourceError::LoginLost));
        assert_eq!(
            stores(&reply(200, NOT_LOGGED_IN)),
            Err(SourceError::LoginLost)
        );
        assert_eq!(
            stores(&reply(500, "")),
            Err(unexpected(
                UnexpectedReason::Status,
                "门店接口返回 HTTP 500"
            ))
        );
        assert_eq!(
            stores(&reply(200, LOGIN_HTML)),
            Err(unexpected(UnexpectedReason::Shape, "门店接口没有返回门店"))
        );
    }

    #[test]
    fn interpret_list_reviews() {
        let list = |reply: &HttpReply| interpret(&list_reviews(), reply);
        assert_eq!(
            list(&failed(HttpFailure::Timeout)),
            Err(SourceError::Timeout)
        );
        assert_eq!(
            list(&failed(HttpFailure::Network)),
            Err(SourceError::Network)
        );
        let Ok(SourceData::Reviews(page)) = list(&reply(200, MT)) else {
            panic!("样本应能解析");
        };
        assert_eq!(
            (page.total, page.reviews.len()),
            (7, 3),
            "样本 total=7、本页 3 条"
        );
        assert_eq!(list(&reply(401, "")), Err(SourceError::LoginLost));
        assert_eq!(
            list(&reply(200, NOT_LOGGED_IN)),
            Err(SourceError::LoginLost)
        );
        assert_eq!(
            list(&reply(403, "<html>")),
            Err(unexpected(
                UnexpectedReason::Status,
                "评价接口返回 HTTP 403"
            ))
        );
        assert_eq!(
            list(&reply(200, BUSY)),
            Err(unexpected(
                UnexpectedReason::Shape,
                "评价接口：响应结构不符（缺少 data.data），接口可能已变更"
            ))
        );
        assert_eq!(
            list(&reply(200, LOGIN_HTML)),
            Err(unexpected(
                UnexpectedReason::Shape,
                "评价接口：响应不是合法 JSON"
            ))
        );
    }

    #[test]
    fn interpret_feedback_errors() {
        let now = Local::now();
        let feedback = |reply: &HttpReply| interpret_feedback(Platform::Meituan, reply, now);
        assert_eq!(
            feedback(&failed(HttpFailure::Timeout)),
            Err(SourceError::Timeout)
        );
        assert_eq!(
            feedback(&failed(HttpFailure::Network)),
            Err(SourceError::Network)
        );
        assert_eq!(feedback(&reply(401, "")), Err(SourceError::LoginLost));
        assert_eq!(
            feedback(&reply(200, NOT_LOGGED_IN)),
            Err(SourceError::LoginLost)
        );
        assert_eq!(
            feedback(&reply(500, "")),
            Err(unexpected(
                UnexpectedReason::Status,
                "经营宝返回错误（HTTP 500）"
            ))
        );
        assert_eq!(
            feedback(&reply(200, LOGIN_HTML)),
            Err(unexpected(UnexpectedReason::Shape, "响应不是合法 JSON"))
        );
        let page = feedback(&reply(200, MT)).unwrap();
        assert_eq!((page.total, page.items.len()), (7, 3));
    }

    #[test]
    fn interpret_reply_errors() {
        assert_eq!(
            interpret_reply(&failed(HttpFailure::Timeout)),
            Err(ReplyError::Source(SourceError::Timeout))
        );
        assert_eq!(
            interpret_reply(&failed(HttpFailure::Network)),
            Err(ReplyError::Source(SourceError::Network))
        );
        assert_eq!(
            interpret_reply(&reply(401, "")),
            Err(ReplyError::Source(SourceError::LoginLost))
        );
        assert_eq!(
            interpret_reply(&reply(200, NOT_LOGGED_IN)),
            Err(ReplyError::Source(SourceError::LoginLost))
        );
        assert_eq!(
            interpret_reply(&reply(
                200,
                r#"{"data":{"resp":{"code":500,"msg":"含有敏感词"}}}"#
            )),
            Err(ReplyError::Rejected {
                message: "回复失败：含有敏感词".into()
            })
        );
        assert_eq!(
            interpret_reply(&reply(200, r#"{"data":{"resp":{"code":200}}}"#)),
            Ok(())
        );
    }

    #[test]
    fn cookie_updates_skip_unparsable_lines() {
        let reply = HttpReply {
            set_cookie: vec![
                "_lxsdk=2; Path=/".into(),
                "garbage".into(),
                "old=; Max-Age=0".into(),
            ],
            ..reply(200, "")
        };
        assert_eq!(
            cookie_updates(&reply),
            [
                CookieUpdate::Set {
                    name: "_lxsdk".into(),
                    value: "2".into()
                },
                CookieUpdate::Remove { name: "old".into() }
            ]
        );
    }
}
