//! 微信公众号（测试号）模板消息：用 appID + appsecret 换 access_token，再给每个接收人各发一条模板消息。
//!
//! appsecret、access_token 都是凭据，而且都拼在请求 URL 里：错误文本不拼 URL、不拼 ureq 的报错，
//! 微信回的 errmsg 里要是带着它们也先抹掉；日志只打 appsecret 的末 4 位。
use rm_core::config::WeChatMpConfig;
use rm_core::notify::{Alert, Notifier, NotifyError, WeChatMpMessage, WeChatMpSecret};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Response;
use ureq::{Agent, Body};

const API_BASE: &str = "https://api.weixin.qq.com";
const TOKEN_PATH: &str = "/cgi-bin/token";
const SEND_PATH: &str = "/cgi-bin/message/template/send";
/// 发送是同步的（主线程上）：网络坏时每个请求最多卡这么久
const TIMEOUT: Duration = Duration::from_secs(5);
/// access_token 到期前这么久就换新的
const REFRESH_MARGIN: Duration = Duration::from_secs(5 * 60);
/// 微信表示 access_token 无效、不是最新、已过期的错误码：换新的重试一次
const STALE_TOKEN_CODES: [i64; 3] = [40001, 40014, 42001];
/// 内存里最多记多少条发到一半的提醒，再多就忘掉最早的
const MAX_PARTIAL: usize = 100;
/// 错误文本里凭据被换成它
const MASK: &str = "***";

/// 微信公众号（测试号）提醒渠道。不 derive Debug：里面有 appsecret 和 access_token
pub struct WeChatMpNotifier {
    /// 5 秒总超时、4xx/5xx 不当错误
    agent: Agent,
    /// 接口地址的开头（测试时指向本机的模拟服务）
    base: String,
    app_id: String,
    secret: WeChatMpSecret,
    template_id: String,
    open_ids: Vec<String>,
    /// 换到的 access_token。发送都在一个线程上，锁只为满足 `Notifier: Sync`
    token: Mutex<Option<CachedToken>>,
    progress: Mutex<PartialDeliveries>,
}

/// 内存里缓存的 access_token
struct CachedToken {
    value: String,
    /// 过了这个时刻就换新的（到期前 5 分钟）
    refresh_at: Instant,
}

/// 发到一半（有人收到、有人没收到）的提醒：提醒标识 → 已经收到的 openid。
/// 发件箱重试时跳过已经收到的人；只在内存里，程序重启后丢了，最坏是给已经收到的人再发一遍
#[derive(Default)]
struct PartialDeliveries {
    /// 记下的先后，超过 [`MAX_PARTIAL`] 条就忘掉最早的
    order: VecDeque<String>,
    delivered: HashMap<String, HashSet<String>>,
}

impl PartialDeliveries {
    fn delivered(&self, identity: &str) -> HashSet<String> {
        self.delivered.get(identity).cloned().unwrap_or_default()
    }

    fn remember(&mut self, identity: &str, delivered: HashSet<String>) {
        if delivered.is_empty() {
            return;
        }
        if !self.delivered.contains_key(identity) {
            self.order.push_back(identity.to_string());
        }
        self.delivered.insert(identity.to_string(), delivered);
        while self.order.len() > MAX_PARTIAL {
            if let Some(oldest) = self.order.pop_front() {
                self.delivered.remove(&oldest);
            }
        }
    }

    /// 全部发到了：同一条提醒以后再来（比如测试消息再点一次）就从头发
    fn forget(&mut self, identity: &str) {
        if self.delivered.remove(identity).is_some() {
            self.order.retain(|known| known != identity);
        }
    }
}

/// 换 access_token 的应答：成功时有 access_token、expires_in，失败时有 errcode、errmsg
#[derive(Deserialize)]
struct TokenReply {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    errcode: i64,
    #[serde(default)]
    errmsg: String,
}

/// 模板消息的请求体
#[derive(Serialize)]
struct TemplateMessage<'a> {
    touser: &'a str,
    template_id: &'a str,
    data: BTreeMap<&'static str, FieldValue<'a>>,
}

/// 模板里一个字段的值：`{"value": …}`
#[derive(Serialize)]
struct FieldValue<'a> {
    value: &'a str,
}

/// 发模板消息的应答：`errcode` 为 0 才算发出去了
#[derive(Deserialize)]
struct SendReply {
    errcode: i64,
    #[serde(default)]
    errmsg: String,
}

/// 给一个人发模板消息没成的原因
enum SendFailure {
    /// 微信说 access_token 无效或过期：换新的再试一次
    StaleToken(NotifyError),
    Other(NotifyError),
}

impl SendFailure {
    fn into_error(self) -> NotifyError {
        match self {
            Self::StaleToken(error) | Self::Other(error) => error,
        }
    }
}

impl WeChatMpNotifier {
    pub const ID: &'static str = "wechat_mp";

    #[must_use]
    pub fn new(config: &WeChatMpConfig, secret: &WeChatMpSecret) -> Self {
        let agent = Config::builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self::with_agent(agent, API_BASE.to_string(), config, secret)
    }

    /// 指向本机的模拟服务（http，不走代理）
    #[cfg(test)]
    fn with_base(base: String, config: &WeChatMpConfig, secret: &WeChatMpSecret) -> Self {
        let agent = Config::builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(None)
            .build()
            .new_agent();
        Self::with_agent(agent, base, config, secret)
    }

    fn with_agent(
        agent: Agent,
        base: String,
        config: &WeChatMpConfig,
        secret: &WeChatMpSecret,
    ) -> Self {
        Self {
            agent,
            base,
            app_id: config.app_id.clone(),
            secret: secret.clone(),
            template_id: config.template_id.clone(),
            open_ids: config.open_ids.clone(),
            token: Mutex::new(None),
            progress: Mutex::new(PartialDeliveries::default()),
        }
    }

    /// 发给每个还没收到这条提醒的人。有人被拒就整条算失败（发件箱会重试），
    /// 已经收到的人记在内存里，重试时跳过；连不上就停下，留到下一轮
    fn deliver(&self, alert: &Alert) -> Result<(), NotifyError> {
        let message = WeChatMpMessage::from_alert(alert);
        let identity = alert.identity();
        let mut delivered = lock_fresh(&self.progress).delivered(&identity);
        let mut rejections: Vec<String> = Vec::new();
        let mut unreachable = None;
        for open_id in &self.open_ids {
            // 已经收到的人跳过（openid 填重了也只发一次）
            if delivered.contains(open_id) {
                continue;
            }
            match self.send_to(open_id, &message) {
                Ok(()) => {
                    delivered.insert(open_id.clone());
                }
                Err(NotifyError::Rejected { reason }) => rejections.push(reason),
                Err(error @ NotifyError::Unreachable { .. }) => {
                    unreachable = Some(error);
                    break;
                }
            }
        }
        let mut progress = lock_fresh(&self.progress);
        if let Some(error) = unreachable {
            progress.remember(&identity, delivered);
            return Err(error);
        }
        let Some(first) = rejections.first() else {
            progress.forget(&identity);
            return Ok(());
        };
        let reason = if rejections.len() == 1 && self.open_ids.len() == 1 {
            first.clone()
        } else {
            format!(
                "{} 个接收人没收到（共 {} 个），第一个原因：{first}",
                rejections.len(),
                self.open_ids.len()
            )
        };
        progress.remember(&identity, delivered);
        Err(NotifyError::Rejected { reason })
    }

    /// 给一个人发；微信说 access_token 失效就换新的重试一次
    fn send_to(&self, open_id: &str, message: &WeChatMpMessage) -> Result<(), NotifyError> {
        let token = self.access_token()?;
        match self.post_template(&token, open_id, message) {
            Ok(()) => Ok(()),
            Err(SendFailure::Other(error)) => Err(error),
            Err(SendFailure::StaleToken(_)) => {
                *lock_fresh(&self.token) = None;
                let token = self.access_token()?;
                self.post_template(&token, open_id, message)
                    .map_err(SendFailure::into_error)
            }
        }
    }

    /// 缓存里的 access_token；没有或快到期了就换新的
    fn access_token(&self) -> Result<String, NotifyError> {
        let mut cached = lock_fresh(&self.token);
        if let Some(token) = cached.as_ref()
            && Instant::now() < token.refresh_at
        {
            return Ok(token.value.clone());
        }
        let fetched = self.fetch_token()?;
        let value = fetched.value.clone();
        *cached = Some(fetched);
        Ok(value)
    }

    fn fetch_token(&self) -> Result<CachedToken, NotifyError> {
        let outcome = self
            .agent
            .get(format!("{}{TOKEN_PATH}", self.base))
            .query("grant_type", "client_credential")
            .query("appid", &self.app_id)
            .query("secret", self.secret.as_str())
            .call();
        let text = reply_text(outcome)?;
        let reply: TokenReply = serde_json::from_str(&text).map_err(|_| unexpected_reply())?;
        if reply.errcode != 0 || reply.access_token.is_empty() {
            return Err(NotifyError::Rejected {
                reason: self.api_error(reply.errcode, &reply.errmsg, &[]),
            });
        }
        let lifetime = Duration::from_secs(reply.expires_in);
        Ok(CachedToken {
            refresh_at: Instant::now() + lifetime.saturating_sub(REFRESH_MARGIN),
            value: reply.access_token,
        })
    }

    fn post_template(
        &self,
        token: &str,
        open_id: &str,
        message: &WeChatMpMessage,
    ) -> Result<(), SendFailure> {
        let data: BTreeMap<&'static str, FieldValue<'_>> = message
            .fields()
            .into_iter()
            .map(|(name, value)| (name, FieldValue { value }))
            .collect();
        let request = TemplateMessage {
            touser: open_id,
            template_id: &self.template_id,
            data,
        };
        let body = serde_json::to_string(&request).map_err(|_| {
            SendFailure::Other(NotifyError::Rejected {
                reason: "微信模板消息没能编成 JSON".into(),
            })
        })?;
        let outcome = self
            .agent
            .post(format!("{}{SEND_PATH}", self.base))
            .query("access_token", token)
            .header("Content-Type", "application/json")
            .send(body.as_str());
        let text = reply_text(outcome).map_err(SendFailure::Other)?;
        let reply: SendReply =
            serde_json::from_str(&text).map_err(|_| SendFailure::Other(unexpected_reply()))?;
        if reply.errcode == 0 {
            return Ok(());
        }
        let error = NotifyError::Rejected {
            reason: self.api_error(reply.errcode, &reply.errmsg, &[token]),
        };
        if STALE_TOKEN_CODES.contains(&reply.errcode) {
            Err(SendFailure::StaleToken(error))
        } else {
            Err(SendFailure::Other(error))
        }
    }

    /// 微信拒绝时给人看的原因：常见错误码换成中文提示，别的带上 errmsg（先抹掉 appsecret 和 tokens）
    fn api_error(&self, code: i64, errmsg: &str, tokens: &[&str]) -> String {
        if let Some(hint) = errcode_hint(code) {
            return format!("微信拒绝（{code}）：{hint}");
        }
        let mut shown = errmsg.replace(self.secret.as_str(), MASK);
        let tokens = tokens.iter().filter(|token| !token.is_empty());
        for token in tokens {
            shown = shown.replace(token, MASK);
        }
        if shown.trim().is_empty() {
            format!("微信拒绝（{code}）")
        } else {
            format!("微信拒绝（{code}）：{shown}")
        }
    }
}

/// 常见错误码的中文提示（设置页测试按钮、发件箱的失败原因里给人看）
fn errcode_hint(code: i64) -> Option<&'static str> {
    let hint = match code {
        -1 => "微信系统繁忙，稍后会自动重试",
        40001 | 40014 | 42001 => {
            "access_token 无效或已过期；一直这样的话请核对 appsecret 有没有重置过"
        }
        40013 => "appID 不对，请到测试号页面复制「appID」",
        40125 => "appsecret 不对，请到测试号页面复制「appsecret」（重置过要重新填）",
        40164 => {
            "调用接口的 IP 不在白名单：测试号一般没有白名单，请核对填的是不是测试号的 appID / appsecret；正式公众号要在「基本配置 → IP 白名单」里加上本机的公网 IP"
        }
        40003 => "接收人 openid 不对，请到测试号页面的用户列表里复制",
        43004 => "接收人没有关注测试号，请让他用微信扫测试号页面上的二维码关注",
        40037 => "模板 ID 不对，请到测试号页面「模板消息接口」里复制",
        47003 => "模板字段对不上，请照抄设置页里的模板内容新建模板",
        45009 => "今天调用接口的次数用完了，明天再试",
        _ => return None,
    };
    Some(hint)
}

/// 拿锁；锁中毒了（之前有人持锁时 panic）就把里面的状态整份换新：
/// token 缓存、发送进度丢了，最多多换一次 token、多发一遍
fn lock_fresh<T: Default>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    let mut poisoned = false;
    loop {
        match mutex.lock() {
            Ok(mut guard) => {
                if poisoned {
                    *guard = T::default();
                }
                return guard;
            }
            Err(_) => {
                poisoned = true;
                mutex.clear_poison();
            }
        }
    }
}

/// HTTP 应答的正文；连不上、超时、非 200 都是错误（错误文本里不拼 URL 和 ureq 的报错）
fn reply_text(outcome: Result<Response<Body>, ureq::Error>) -> Result<String, NotifyError> {
    let mut response = match outcome {
        Ok(response) => response,
        Err(ureq::Error::Timeout(_)) => {
            return Err(NotifyError::Unreachable {
                reason: "微信没有响应（超时 5 秒）".into(),
            });
        }
        Err(_) => {
            return Err(NotifyError::Unreachable {
                reason: "连不上微信（网络错误）".into(),
            });
        }
    };
    let status = response.status().as_u16();
    if status != 200 {
        return Err(NotifyError::Rejected {
            reason: format!("微信返回 HTTP {status}"),
        });
    }
    Ok(response.body_mut().read_to_string().unwrap_or_default())
}

fn unexpected_reply() -> NotifyError {
    NotifyError::Rejected {
        reason: "微信返回的不是预期的内容".into(),
    }
}

impl Notifier for WeChatMpNotifier {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
        let outcome = self.deliver(alert);
        match &outcome {
            Ok(()) => tracing::debug!(
                "微信公众号模板消息已发出（appsecret …{}）",
                self.secret.tail()
            ),
            Err(e) => tracing::warn!(
                "微信公众号模板消息没发出去（appsecret …{}）：{e}",
                self.secret.tail()
            ),
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};
    use rm_core::notify::AlertKind;
    use rm_core::{Platform, Review};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    const APP_ID: &str = "wx0123456789abcdef";
    const SECRET: &str = "secret0123456789secret0123456789";
    const TEMPLATE_ID: &str = "template-0001";
    const ALICE: &str = "o6_alice_0000000000000000000";
    const BOB: &str = "o6_bob_00000000000000000000";
    const OK: &str = r#"{"errcode":0,"errmsg":"ok"}"#;

    /// 模拟服务收到的一个请求
    #[derive(Debug)]
    struct Received {
        method: String,
        /// 路径加查询串
        target: String,
        body: String,
    }

    impl Received {
        fn is_token(&self) -> bool {
            self.target.starts_with("/cgi-bin/token?")
        }

        fn json(&self) -> serde_json::Value {
            serde_json::from_str(&self.body).unwrap()
        }

        fn touser(&self) -> String {
            self.json()["touser"].as_str().unwrap().to_string()
        }
    }

    /// 本机模拟的微信接口
    struct FakeWeChat {
        base: String,
        received: mpsc::Receiver<Received>,
    }

    impl FakeWeChat {
        /// 每个连接接一个请求，用 reply 算出应答（状态码 + 正文）。
        /// 先把请求送进通道再回应答：send 返回时它发过的请求都已经在通道里了
        fn serve(mut reply: impl FnMut(&Received) -> (u16, String) + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (sender, receiver) = mpsc::channel();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { return };
                    let mut reader = BufReader::new(stream);
                    let mut request_line = String::new();
                    reader.read_line(&mut request_line).unwrap();
                    let mut parts = request_line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_string();
                    let target = parts.next().unwrap_or_default().to_string();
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
                    let mut body = vec![0; content_length];
                    reader.read_exact(&mut body).unwrap();
                    let received = Received {
                        method,
                        target,
                        body: String::from_utf8(body).unwrap(),
                    };
                    let (status, reply_body) = reply(&received);
                    if sender.send(received).is_err() {
                        return;
                    }
                    let response = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply_body}",
                        reply_body.len()
                    );
                    let _ = reader.get_mut().write_all(response.as_bytes());
                }
            });
            Self {
                base: format!("http://127.0.0.1:{port}"),
                received: receiver,
            }
        }

        /// 到现在为止收到的请求
        fn drain(&self) -> Vec<Received> {
            self.received.try_iter().collect()
        }
    }

    fn token(value: &str, expires_in: u64) -> (u16, String) {
        (
            200,
            format!(r#"{{"access_token":"{value}","expires_in":{expires_in}}}"#),
        )
    }

    fn ok() -> (u16, String) {
        (200, OK.into())
    }

    fn errcode(code: i64, message: &str) -> (u16, String) {
        (200, format!(r#"{{"errcode":{code},"errmsg":"{message}"}}"#))
    }

    /// 换 token 一律给 TOKEN-1（7200 秒），发送一律成功
    fn happy(received: &Received) -> (u16, String) {
        if received.is_token() {
            token("TOKEN-1", 7200)
        } else {
            ok()
        }
    }

    fn notifier_at(base: String, open_ids: &[&str]) -> WeChatMpNotifier {
        let config = WeChatMpConfig {
            enabled: true,
            app_id: APP_ID.into(),
            template_id: TEMPLATE_ID.into(),
            open_ids: open_ids
                .iter()
                .map(|open_id| (*open_id).to_string())
                .collect(),
        };
        WeChatMpNotifier::with_base(base, &config, &SECRET.parse().unwrap())
    }

    fn notifier(fake: &FakeWeChat, open_ids: &[&str]) -> WeChatMpNotifier {
        notifier_at(fake.base.clone(), open_ids)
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

    fn login_lost() -> Alert {
        Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。")
    }

    fn token_requests(received: &[Received]) -> usize {
        received.iter().filter(|request| request.is_token()).count()
    }

    #[test]
    fn fetches_token_then_sends_template() {
        let fake = FakeWeChat::serve(happy);
        let alert = Alert::from_review(&review());
        assert_eq!(notifier(&fake, &[ALICE]).send(&alert), Ok(()));
        let received = fake.drain();
        assert_eq!(received.len(), 2, "{received:?}");
        assert_eq!(received[0].method, "GET");
        assert_eq!(
            received[0].target,
            format!("/cgi-bin/token?grant_type=client_credential&appid={APP_ID}&secret={SECRET}")
        );
        assert_eq!(received[1].method, "POST");
        assert_eq!(
            received[1].target,
            "/cgi-bin/message/template/send?access_token=TOKEN-1"
        );
        let body = received[1].json();
        assert_eq!(body["touser"], ALICE);
        assert_eq!(body["template_id"], TEMPLATE_ID);
        let message = WeChatMpMessage::from_alert(&alert);
        for (name, value) in message.fields() {
            assert_eq!(body["data"][name]["value"], value, "{name}");
        }
        assert_eq!(body["data"]["title"]["value"], "新差评");
    }

    #[test]
    fn sends_to_every_recipient_with_one_token() {
        let fake = FakeWeChat::serve(happy);
        assert_eq!(notifier(&fake, &[ALICE, BOB]).send(&login_lost()), Ok(()));
        let received = fake.drain();
        assert_eq!(token_requests(&received), 1);
        let recipients: Vec<String> = received
            .iter()
            .filter(|request| !request.is_token())
            .map(Received::touser)
            .collect();
        assert_eq!(recipients, [ALICE, BOB]);
        assert_eq!(received[1].json()["data"]["platform"]["value"], "-");
    }

    #[test]
    fn reuses_cached_token() {
        let fake = FakeWeChat::serve(happy);
        let notifier = notifier(&fake, &[ALICE]);
        assert_eq!(notifier.send(&login_lost()), Ok(()));
        assert_eq!(notifier.send(&Alert::from_review(&review())), Ok(()));
        let received = fake.drain();
        assert_eq!(received.len(), 3, "{received:?}");
        assert_eq!(token_requests(&received), 1, "第二条沿用缓存的 token");
    }

    #[test]
    fn refetches_token_near_expiry() {
        let mut issued = 0;
        let fake = FakeWeChat::serve(move |received| {
            if received.is_token() {
                issued += 1;
                // 300 秒 = 不到换新的余量：下一次发送前就该换
                token(&format!("TOKEN-{issued}"), 300)
            } else {
                ok()
            }
        });
        let notifier = notifier(&fake, &[ALICE]);
        assert_eq!(notifier.send(&login_lost()), Ok(()));
        assert_eq!(notifier.send(&Alert::from_review(&review())), Ok(()));
        let received = fake.drain();
        assert_eq!(token_requests(&received), 2, "{received:?}");
        assert!(
            received[3].target.ends_with("access_token=TOKEN-2"),
            "{received:?}"
        );
    }

    #[test]
    fn stale_token_is_refreshed_and_retried_once() {
        let mut issued = 0;
        let fake = FakeWeChat::serve(move |received| {
            if received.is_token() {
                issued += 1;
                token(&format!("TOKEN-{issued}"), 7200)
            } else if received.target.ends_with("TOKEN-1") {
                errcode(40001, "invalid credential")
            } else {
                ok()
            }
        });
        assert_eq!(notifier(&fake, &[ALICE]).send(&login_lost()), Ok(()));
        let received = fake.drain();
        let targets: Vec<&str> = received
            .iter()
            .map(|request| request.target.as_str())
            .collect();
        assert_eq!(targets.len(), 4, "{targets:?}");
        assert!(targets[2].starts_with("/cgi-bin/token?"), "{targets:?}");
        assert!(targets[3].ends_with("access_token=TOKEN-2"), "{targets:?}");
    }

    #[test]
    fn stale_token_twice_is_rejected() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                errcode(42001, "access_token expired")
            }
        });
        let error = notifier(&fake, &[ALICE]).send(&login_lost()).unwrap_err();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("42001"), "{error}");
        assert_eq!(fake.drain().len(), 4, "只重试一次");
    }

    #[test]
    fn partial_failure_retries_only_failed_recipients() {
        let mut bob_tries = 0;
        let fake = FakeWeChat::serve(move |received| {
            if received.is_token() {
                return token("TOKEN-1", 7200);
            }
            if received.touser() == BOB {
                bob_tries += 1;
                if bob_tries == 1 {
                    return errcode(43004, "require subscribe");
                }
            }
            ok()
        });
        let notifier = notifier(&fake, &[ALICE, BOB]);
        let alert = Alert::from_review(&review());
        let error = notifier.send(&alert).unwrap_err();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("43004"), "{error}");
        assert_eq!(fake.drain().len(), 3);

        assert_eq!(notifier.send(&alert), Ok(()), "重试");
        let retried: Vec<String> = fake.drain().iter().map(Received::touser).collect();
        assert_eq!(retried, [BOB], "已经收到的人不再发");

        assert_eq!(notifier.send(&alert), Ok(()), "全发成功后忘掉进度");
        let again: Vec<String> = fake.drain().iter().map(Received::touser).collect();
        assert_eq!(again, [ALICE, BOB]);
    }

    #[test]
    fn errcode_is_rejected_with_hint() {
        let fake = FakeWeChat::serve(|_| errcode(40164, "invalid ip 1.2.3.4, not in whitelist"));
        let error = notifier(&fake, &[ALICE]).send(&login_lost()).unwrap_err();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("40164"), "{error}");
        assert!(error.to_string().contains("白名单"), "{error}");

        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                errcode(43004, "require subscribe")
            }
        });
        let error = notifier(&fake, &[ALICE]).send(&login_lost()).unwrap_err();
        assert!(error.to_string().contains("关注"), "{error}");
    }

    fn http_failure() -> NotifyError {
        let fake = FakeWeChat::serve(|_| (500, "oops".into()));
        notifier(&fake, &[ALICE]).send(&login_lost()).unwrap_err()
    }

    fn unreachable_failure() -> NotifyError {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        notifier_at(format!("http://127.0.0.1:{port}"), &[ALICE])
            .send(&login_lost())
            .unwrap_err()
    }

    #[test]
    fn http_error_is_rejected() {
        let error = http_failure();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("500"), "{error}");
    }

    #[test]
    fn unreachable_is_unreachable() {
        let error = unreachable_failure();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn errors_never_contain_secret_or_token() {
        // 微信回的 errmsg 里就算带着 appsecret、access_token，也不能原样进报错
        let echo_secret = FakeWeChat::serve(|_| errcode(40013, &format!("bad secret {SECRET}")));
        let echo_token = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                errcode(99999, &format!("weird TOKEN-1 {SECRET}"))
            }
        });
        let errors = [
            notifier(&echo_secret, &[ALICE])
                .send(&login_lost())
                .unwrap_err(),
            notifier(&echo_token, &[ALICE])
                .send(&login_lost())
                .unwrap_err(),
            http_failure(),
            unreachable_failure(),
        ];
        for error in errors {
            let text = error.to_string();
            assert!(!text.contains(SECRET), "{text}");
            assert!(!text.contains("TOKEN-1"), "{text}");
        }
    }

    #[test]
    fn id_is_wechat_mp() {
        let notifier = notifier_at("http://127.0.0.1:1".into(), &[ALICE]);
        assert_eq!(notifier.id(), "wechat_mp");
    }
}
