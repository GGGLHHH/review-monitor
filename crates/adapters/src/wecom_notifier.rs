//! 企业微信群机器人：把提醒按模板发到群里，新差评 @ 指定的人。
//!
//! 机器人地址里的 key 就是发消息的凭据：错误文本里不拼 ureq 的报错（可能带着地址），日志只打 key 末 4 位。
use rm_core::config::MENTION_ALL;
use rm_core::notify::{Alert, AlertKind, MessageTemplate, Notifier, NotifyError, WebhookUrl};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use ureq::Agent;
use ureq::config::Config;

/// 一条最多等这么久（电脑版在推送线程上发，不卡界面）
const TIMEOUT: Duration = Duration::from_secs(5);
/// 企业微信表示「@ 所有人」的写法
const WECOM_MENTION_ALL: &str = "@all";
/// 企业微信那边临时的问题：系统繁忙、发得太频繁（一个机器人每分钟最多 20 条，补推一多就会碰上）。
/// 当连不上处理：下一轮再发、不记失败次数
const TRANSIENT_CODES: [i64; 2] = [-1, 45009];
/// 机器人地址失效了（机器人被移出群或删掉了）：配置问题，不记失败次数、暂停并提示，换了地址后积压的自动补发
const DEAD_WEBHOOK_CODE: i64 = 93000;

/// 企业微信群提醒渠道。不 derive Debug：里面有完整的机器人地址
pub struct WeComNotifier {
    /// 5 秒总超时、4xx/5xx 不当错误
    agent: Agent,
    endpoint: String,
    /// key 的末 4 位，打日志用
    key_tail: String,
    /// 已换成企业微信的写法（「所有人」→ `@all`）
    mention_mobiles: Vec<String>,
    template: MessageTemplate,
}

/// 请求体：`{"msgtype":"text","text":{…}}`
#[derive(Serialize)]
struct TextMessage<'a> {
    msgtype: &'static str,
    text: TextContent<'a>,
}

#[derive(Serialize)]
struct TextContent<'a> {
    content: String,
    /// 只有新差评、并且设了要 @ 的人才带这个键
    #[serde(skip_serializing_if = "Option::is_none")]
    mentioned_mobile_list: Option<&'a [String]>,
}

/// 企业微信的应答：`errcode` 为 0 才算发出去了
#[derive(Deserialize)]
struct WeComReply {
    errcode: i64,
    #[serde(default)]
    errmsg: String,
}

impl WeComNotifier {
    pub const ID: &'static str = "wecom";

    #[must_use]
    pub fn new(
        webhook: &WebhookUrl,
        mention_mobiles: Vec<String>,
        template: MessageTemplate,
    ) -> Self {
        let agent = Config::builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self {
            agent,
            endpoint: webhook.as_str().to_string(),
            key_tail: webhook.key_tail().to_string(),
            mention_mobiles: wecom_mentions(mention_mobiles),
            template,
        }
    }

    /// 指向本机的模拟服务（http，不走代理）；key_tail 取 endpoint 里 `key=` 之后的末 4 位
    #[cfg(test)]
    fn with_endpoint(
        endpoint: String,
        mention_mobiles: Vec<String>,
        template: MessageTemplate,
    ) -> Self {
        let agent = Config::builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(None)
            .build()
            .new_agent();
        let key = endpoint.split_once("key=").map_or("", |(_, key)| key);
        let key_tail: String = key
            .chars()
            .skip(key.chars().count().saturating_sub(4))
            .collect();
        Self {
            agent,
            endpoint,
            key_tail,
            mention_mobiles: wecom_mentions(mention_mobiles),
            template,
        }
    }

    fn post(&self, alert: &Alert) -> Result<(), NotifyError> {
        let mentions = alert.kind == AlertKind::NewBadReview && !self.mention_mobiles.is_empty();
        let message = TextMessage {
            msgtype: "text",
            text: TextContent {
                content: self.template.render(alert),
                mentioned_mobile_list: mentions.then_some(self.mention_mobiles.as_slice()),
            },
        };
        let body = serde_json::to_string(&message).map_err(|_| NotifyError::Rejected {
            reason: "企业微信消息没能编成 JSON".into(),
        })?;
        let outcome = self
            .agent
            .post(&self.endpoint)
            .header("Content-Type", "application/json")
            .send(body.as_str());
        let mut response = match outcome {
            Ok(response) => response,
            Err(ureq::Error::Timeout(_)) => {
                return Err(NotifyError::Unreachable {
                    reason: "企业微信没有响应（超时 5 秒）".into(),
                });
            }
            Err(_) => {
                return Err(NotifyError::Unreachable {
                    reason: "连不上企业微信（网络错误）".into(),
                });
            }
        };
        let status = response.status().as_u16();
        if status >= 500 {
            // 企业微信那边临时出错：留到下一轮再发，不记失败次数
            return Err(NotifyError::Unreachable {
                reason: format!("企业微信返回 HTTP {status}，稍后自动重试"),
            });
        }
        if status != 200 {
            return Err(NotifyError::Rejected {
                reason: format!("企业微信返回 HTTP {status}"),
            });
        }
        let text = response.body_mut().read_to_string().unwrap_or_default();
        let reply: WeComReply = serde_json::from_str(&text).map_err(|_| NotifyError::Rejected {
            reason: "企业微信返回的不是预期的内容".into(),
        })?;
        if reply.errcode != 0 {
            let reason = format!("企业微信拒绝：{} {}", reply.errcode, reply.errmsg);
            return Err(if TRANSIENT_CODES.contains(&reply.errcode) {
                NotifyError::Unreachable { reason }
            } else if reply.errcode == DEAD_WEBHOOK_CODE {
                NotifyError::Misconfigured {
                    reason: format!(
                        "{reason}（机器人地址失效了，机器人可能被移出群或删除了，请到设置里换一个机器人地址）"
                    ),
                }
            } else {
                NotifyError::Rejected { reason }
            });
        }
        Ok(())
    }
}

/// 设置里的手机号换成企业微信的写法：「所有人」→ `@all`
fn wecom_mentions(mention_mobiles: Vec<String>) -> Vec<String> {
    mention_mobiles
        .into_iter()
        .map(|mobile| {
            if mobile == MENTION_ALL {
                WECOM_MENTION_ALL.to_string()
            } else {
                mobile
            }
        })
        .collect()
}

impl Notifier for WeComNotifier {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
        let outcome = self.post(alert);
        match &outcome {
            Ok(()) => tracing::debug!("企业微信已发出（key …{}）", self.key_tail),
            Err(e) => tracing::warn!("企业微信没发出去（key …{}）：{e}", self.key_tail),
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};
    use rm_core::notify::WEBHOOK_PREFIX;
    use rm_core::{Platform, Review};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    const OK: &str = r#"{"errcode":0,"errmsg":"ok"}"#;

    /// 本机模拟的企业微信
    struct FakeWeCom {
        /// 带 key 的完整发送地址
        endpoint: String,
        /// 收到的请求体
        received: mpsc::Receiver<String>,
    }

    /// 本机模拟企业微信：接一个请求，回 `status` + `body`，把收到的请求体送进通道
    fn serve_once(status: u16, body: &'static str) -> FakeWeCom {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut content_length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    content_length = value.trim().parse().unwrap();
                }
            }
            let mut request_body = vec![0; content_length];
            reader.read_exact(&mut request_body).unwrap();
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader.get_mut().write_all(reply.as_bytes()).unwrap();
            let _ = sender.send(String::from_utf8(request_body).unwrap());
        });
        FakeWeCom {
            endpoint: format!("http://127.0.0.1:{port}/cgi-bin/webhook/send?key=secretkey-0001"),
            received: receiver,
        }
    }

    fn received(receiver: &mpsc::Receiver<String>) -> serde_json::Value {
        let body = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        serde_json::from_str(&body).unwrap()
    }

    fn review() -> Review {
        Review {
            key: "dp:1".into(),
            platform: Platform::Dianping,
            feedback_id: 1,
            add_time: Local.with_ymd_and_hms(2026, 11, 10, 19, 49, 0).unwrap(),
            star: 1.0,
            content: "菜凉了".into(),
            replied: false,
            source: String::new(),
            poi_name: "江边店".into(),
            user_name: String::new(),
        }
    }

    fn notifier(endpoint: String) -> WeComNotifier {
        WeComNotifier::with_endpoint(
            endpoint,
            vec!["13800000000".into(), "所有人".into()],
            MessageTemplate::default(),
        )
    }

    fn login_lost() -> Alert {
        Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。")
    }

    #[test]
    fn sends_text_with_mentions() {
        let wecom = serve_once(200, OK);
        let alert = Alert::from_review(&review());
        assert_eq!(notifier(wecom.endpoint).send(&alert), Ok(()));
        let body = received(&wecom.received);
        assert_eq!(body["msgtype"], "text");
        assert_eq!(
            body["text"]["content"],
            MessageTemplate::default().render(&alert)
        );
        assert_eq!(
            body["text"]["mentioned_mobile_list"],
            serde_json::json!(["13800000000", "@all"])
        );
    }

    #[test]
    fn system_alert_mentions_nobody() {
        let wecom = serve_once(200, OK);
        assert_eq!(notifier(wecom.endpoint).send(&login_lost()), Ok(()));
        let body = received(&wecom.received);
        assert_eq!(body["text"]["content"], "需要重新登录\n请打开程序登录。");
        assert!(
            body["text"].get("mentioned_mobile_list").is_none(),
            "{body}"
        );
    }

    fn errcode_failure() -> NotifyError {
        let wecom = serve_once(200, r#"{"errcode":40008,"errmsg":"invalid message type"}"#);
        notifier(wecom.endpoint).send(&login_lost()).unwrap_err()
    }

    fn http_failure() -> NotifyError {
        let wecom = serve_once(404, "oops");
        notifier(wecom.endpoint).send(&login_lost()).unwrap_err()
    }

    fn unreachable_failure() -> NotifyError {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let endpoint = format!("http://127.0.0.1:{port}/cgi-bin/webhook/send?key=secretkey-0001");
        notifier(endpoint).send(&login_lost()).unwrap_err()
    }

    #[test]
    fn errcode_is_failure() {
        let error = errcode_failure();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("40008"), "{error}");
    }

    #[test]
    fn http_error_is_failure() {
        let error = http_failure();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("404"), "{error}");
    }

    /// 机器人被删了：配置问题，暂停并提示换地址，不算一次失败
    #[test]
    fn dead_webhook_pauses_channel() {
        let wecom = serve_once(200, r#"{"errcode":93000,"errmsg":"invalid webhook url"}"#);
        let error = notifier(wecom.endpoint).send(&login_lost()).unwrap_err();
        assert!(
            matches!(&error, NotifyError::Misconfigured { reason } if reason.contains("机器人地址")),
            "{error:?}"
        );
    }

    /// 企业微信网关 5xx：下一轮再发，不记失败次数
    #[test]
    fn server_error_waits_instead_of_counting() {
        let wecom = serve_once(502, "bad gateway");
        let error = notifier(wecom.endpoint).send(&login_lost()).unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    /// 发得太频繁（每分钟超过 20 条）：等等再发，不记失败次数
    #[test]
    fn rate_limit_waits_instead_of_counting() {
        let wecom = serve_once(200, r#"{"errcode":45009,"errmsg":"api freq out of limit"}"#);
        let error = notifier(wecom.endpoint).send(&login_lost()).unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("45009"), "{error}");
    }

    #[test]
    fn unreachable_is_failure() {
        let error = unreachable_failure();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn errors_never_contain_key() {
        for error in [errcode_failure(), http_failure(), unreachable_failure()] {
            assert!(!error.to_string().contains("secretkey"), "{error}");
        }
    }

    #[test]
    fn id_is_wecom() {
        let webhook: WebhookUrl = format!("{WEBHOOK_PREFIX}secretkey-0001").parse().unwrap();
        let notifier = WeComNotifier::new(&webhook, vec![], MessageTemplate::default());
        assert_eq!(notifier.id(), "wecom");
        assert_eq!(notifier.key_tail, "0001");
    }
}
