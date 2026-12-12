//! 微信公众号（测试号）模板消息：用 appID + appsecret 换 access_token，再给每个接收人各发一条模板消息；
//! 设置页「刷新关注者」也走这里拉关注者列表。
//!
//! appsecret、access_token 都是凭据：appsecret 放在换 token 的请求体里，access_token 拼在请求 URL 里。
//! 错误文本不拼 URL、不拼 ureq 的报错，微信回的 errmsg 里要是带着它们也先抹掉；日志只打 appsecret 的末 4 位。
//!
//! token 用 stable_token 换：有效期内谁来要都给同一个，不会像 `/cgi-bin/token` 那样一换就把别处手里的顶掉。
//! token、在用的模板、发到一半的进度在进程里按测试号共用一份（见 [`shared_state`]）。
use crate::meituan::REVIEWS_PAGE;
use chrono::{Local, TimeZone};
use rm_core::config::WeChatMpConfig;
use rm_core::notify::{
    Alert, AlertKind, Notifier, NotifyError, WeChatMpFollower, WeChatMpMessage, WeChatMpSecret,
    WeChatMpTemplate,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Response;
use ureq::{Agent, Body};

const API_BASE: &str = "https://api.weixin.qq.com";
const TOKEN_PATH: &str = "/cgi-bin/stable_token";
const SEND_PATH: &str = "/cgi-bin/message/template/send";
/// 关注者列表（一页最多 1 万个 openid）
const FOLLOWERS_PATH: &str = "/cgi-bin/user/get";
/// 一个关注者的信息（要它的关注时间）
const USER_INFO_PATH: &str = "/cgi-bin/user/info";
/// 测试号里建好的模板列表
const TEMPLATES_PATH: &str = "/cgi-bin/template/get_all_private_template";
/// 微信表示模板 ID 不对（比如模板在测试号里删了）的错误码：重新挑一个再发一次
const BAD_TEMPLATE_CODE: i64 = 40037;
/// 测试号里一个字段对得上的模板都没有时给人看的原因
const NO_TEMPLATE: &str = "测试号里没有字段对得上的模板：请在测试号页面「模板消息接口」里新增模板，内容照抄设置页里的模板内容";
/// 关注者列表最多翻几页：微信要是一直给同一个 next_openid，也不会转不出来
const MAX_FOLLOWER_PAGES: usize = 100;
/// 一个请求最多等这么久（电脑版在推送线程上发，不卡界面）
const TIMEOUT: Duration = Duration::from_secs(5);
/// access_token 到期前这么久就换新的
const REFRESH_MARGIN: Duration = Duration::from_secs(5 * 60);
/// 微信表示 access_token 无效、不是最新、已过期的错误码：换新的重试一次
const STALE_TOKEN_CODES: [i64; 3] = [40001, 40014, 42001];
/// 微信那边临时的问题：系统繁忙、当天接口额度用完。当连不上处理（下一轮再发、不记失败次数），
/// 不能重试几次就放弃——放弃了这条差评就再也推不出去
const TRANSIENT_CODES: [i64; 2] = [-1, 45009];
/// 只对这一个接收人发不了、重试也没用：没关注（取关了）、openid 不对、没有这个用户
const RECIPIENT_GONE_CODES: [i64; 3] = [43004, 40003, 46004];
/// 配置不对：appID、appsecret、IP 白名单、模板不存在、模板字段对不上、没有接口权限。修好之前每条都会失败：
/// 不记失败次数、暂停这个渠道并在主界面提示，修好后积压的自动补发（记次数的话会被放弃，修好也补不回来）
const CONFIG_CODES: [i64; 6] = [40013, 40125, 40164, 40037, 47003, 48001];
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
    /// 收提醒的人的 openid（配置里开着「接收提醒」的）
    open_ids: Vec<String>,
    /// token、模板、发送进度：同一个测试号在进程里共用一份
    shared: Arc<Shared>,
}

/// 同一个测试号在进程里共用的状态。设置页每改一次都会重建渠道，「推送微信」、发测试、刷新关注者
/// 也各自新建 notifier：各管各的就会反复换 token、丢掉发到一半的进度（重试时给已经收到的人再发一遍）
#[derive(Default)]
struct Shared {
    /// 在用的模板 ID：配置里没写、或者被微信说不对了，就从测试号的模板里挑一个字段对得上的
    template: Mutex<Option<String>>,
    /// 换到的 access_token
    token: Mutex<Option<CachedToken>>,
    progress: Mutex<PartialDeliveries>,
}

/// 按「接口地址 + appID」取共用的状态（测试时每个模拟服务的地址不同，互不影响）
fn shared_state(base: &str, app_id: &str) -> Arc<Shared> {
    static ALL: OnceLock<Mutex<HashMap<String, Arc<Shared>>>> = OnceLock::new();
    let mut all = lock_fresh(ALL.get_or_init(Mutex::default));
    Arc::clone(all.entry(format!("{base}\n{app_id}")).or_default())
}

/// 换 token 时要不要强制换新
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refresh {
    /// 缓存里的还能用就用它；不能用了向微信要（有效期内给的是同一个）
    IfNeeded,
    /// 微信说手里的 token 失效了：要一个新的
    Force,
}

/// stable_token 的请求体
#[derive(Serialize)]
struct StableTokenRequest<'a> {
    grant_type: &'static str,
    appid: &'a str,
    secret: &'a str,
    force_refresh: bool,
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
    /// 点消息打开的网页；没有就不写这个键（点了不跳转）
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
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

/// 关注者列表的一页。出错时只有 errcode、errmsg；一个都没有时没有 data 字段
#[derive(Deserialize)]
struct FollowersPage {
    #[serde(default)]
    errcode: i64,
    #[serde(default)]
    errmsg: String,
    /// 关注者总数
    #[serde(default)]
    total: usize,
    #[serde(default)]
    data: FollowersPageData,
    /// 下一页从它后面开始；空串表示没有了
    #[serde(default)]
    next_openid: String,
}

/// 一页里的 openid：`{"openid": [...]}`
#[derive(Default, Deserialize)]
struct FollowersPageData {
    #[serde(default)]
    openid: Vec<String>,
}

/// 一个关注者的信息，只取用得上的字段（昵称微信恒给空串）
#[derive(Deserialize)]
struct UserInfo {
    #[serde(default)]
    errcode: i64,
    #[serde(default)]
    errmsg: String,
    /// 0 表示已经取消关注
    #[serde(default)]
    subscribe: i64,
    /// 关注时间，Unix 秒
    #[serde(default)]
    subscribe_time: i64,
}

/// 带 access_token 调一次接口没成的原因
enum CallFailure {
    /// 微信说 access_token 无效或过期：换新的再试一次
    StaleToken(NotifyError),
    /// 微信说模板 ID 不对：重新挑模板再试一次
    BadTemplate(NotifyError),
    /// 这个接收人永远收不到（取关等）：跳过他，别人照常
    RecipientGone(NotifyError),
    Other(NotifyError),
}

impl CallFailure {
    fn into_error(self) -> NotifyError {
        match self {
            Self::StaleToken(error)
            | Self::BadTemplate(error)
            | Self::RecipientGone(error)
            | Self::Other(error) => error,
        }
    }
}

/// 模板列表的应答：成功时有 template_list，失败时有 errcode、errmsg
#[derive(Deserialize)]
struct TemplateList {
    #[serde(default)]
    template_list: Vec<TemplateItem>,
    #[serde(default)]
    errcode: i64,
    #[serde(default)]
    errmsg: String,
}

/// 模板列表里的一个模板
#[derive(Deserialize)]
struct TemplateItem {
    template_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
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
        let shared = shared_state(&base, &config.app_id);
        if !config.template_id.is_empty() {
            *lock_fresh(&shared.template) = Some(config.template_id.clone());
        }
        Self {
            agent,
            base,
            app_id: config.app_id.clone(),
            secret: secret.clone(),
            open_ids: config.receiving_open_ids(),
            shared,
        }
    }

    /// 关注测试号的人和各自的关注时间，顺序同微信给的；已取消关注（subscribe=0）的不算。
    /// 网络请求是同步的（每人还要单查一次关注时间），只在设置页「刷新关注者」时在后台线程里调。
    /// 某个人的关注时间查不到不算失败，列出来、不带时间；连不上、列表拉不下来才是失败
    pub fn followers(&self) -> Result<Vec<WeChatMpFollower>, NotifyError> {
        let open_ids = self.follower_open_ids()?;
        let mut followers = Vec::new();
        for open_id in open_ids {
            match self.with_fresh_token(|token| self.user_info(token, &open_id)) {
                Ok(info) if info.subscribe == 0 => {}
                Ok(info) => followers.push(WeChatMpFollower {
                    open_id,
                    subscribed_at: subscribed_at(info.subscribe_time),
                }),
                Err(NotifyError::Rejected { reason }) => {
                    tracing::warn!(
                        "查关注者的关注时间失败（appsecret …{}）：{reason}",
                        self.secret.tail()
                    );
                    followers.push(WeChatMpFollower {
                        open_id,
                        subscribed_at: None,
                    });
                }
                Err(
                    error @ (NotifyError::Unreachable { .. } | NotifyError::Misconfigured { .. }),
                ) => {
                    return Err(error);
                }
            }
        }
        tracing::debug!(
            "拉到 {} 个关注者（appsecret …{}）",
            followers.len(),
            self.secret.tail()
        );
        Ok(followers)
    }

    /// 翻完关注者列表的每一页
    fn follower_open_ids(&self) -> Result<Vec<String>, NotifyError> {
        let mut open_ids: Vec<String> = Vec::new();
        let mut next = String::new();
        for _ in 0..MAX_FOLLOWER_PAGES {
            let page = self.with_fresh_token(|token| self.followers_page(token, &next))?;
            if page.data.openid.is_empty() {
                break;
            }
            open_ids.extend(page.data.openid);
            let all_listed = page.total > 0 && open_ids.len() >= page.total;
            if all_listed || page.next_openid.is_empty() || page.next_openid == next {
                break;
            }
            next = page.next_openid;
        }
        Ok(open_ids)
    }

    /// 关注者列表的一页：next 为空就是第一页
    fn followers_page(&self, token: &str, next: &str) -> Result<FollowersPage, CallFailure> {
        let mut request = self
            .agent
            .get(format!("{}{FOLLOWERS_PATH}", self.base))
            .query("access_token", token);
        if !next.is_empty() {
            request = request.query("next_openid", next);
        }
        let text = reply_text(request.call()).map_err(CallFailure::Other)?;
        let page: FollowersPage =
            serde_json::from_str(&text).map_err(|_| CallFailure::Other(unexpected_reply()))?;
        if page.errcode != 0 {
            return Err(self.call_failure(page.errcode, &page.errmsg, token));
        }
        Ok(page)
    }

    fn user_info(&self, token: &str, open_id: &str) -> Result<UserInfo, CallFailure> {
        let outcome = self
            .agent
            .get(format!("{}{USER_INFO_PATH}", self.base))
            .query("access_token", token)
            .query("openid", open_id)
            .query("lang", "zh_CN")
            .call();
        let text = reply_text(outcome).map_err(CallFailure::Other)?;
        let info: UserInfo =
            serde_json::from_str(&text).map_err(|_| CallFailure::Other(unexpected_reply()))?;
        if info.errcode != 0 {
            return Err(self.call_failure(info.errcode, &info.errmsg, token));
        }
        Ok(info)
    }

    /// 发给每个还没收到这条提醒的人。有人被拒就整条算失败（发件箱会重试），
    /// 已经收到的人记在内存里，重试时跳过；连不上就停下，留到下一轮。
    /// 对某个人永远发不了的（取关、openid 不对）跳过他：别人收到了就算成功，谁都没收到才算失败
    fn deliver(&self, alert: &Alert) -> Result<(), NotifyError> {
        let message = WeChatMpMessage::from_alert(alert);
        let link = review_link(alert);
        let identity = alert.identity();
        let mut delivered = lock_fresh(&self.shared.progress).delivered(&identity);
        let mut rejections: Vec<String> = Vec::new();
        let mut gone: Vec<String> = Vec::new();
        let mut unreachable = None;
        for open_id in &self.open_ids {
            // 已经收到的人跳过（openid 填重了也只发一次）
            if delivered.contains(open_id) {
                continue;
            }
            match self.send_to(open_id, &message, link) {
                Ok(()) => {
                    delivered.insert(open_id.clone());
                }
                Err(CallFailure::RecipientGone(
                    NotifyError::Rejected { reason }
                    | NotifyError::Unreachable { reason }
                    | NotifyError::Misconfigured { reason },
                )) => gone.push(reason),
                Err(failure) => match failure.into_error() {
                    NotifyError::Rejected { reason } => rejections.push(reason),
                    error @ (NotifyError::Unreachable { .. }
                    | NotifyError::Misconfigured { .. }) => {
                        unreachable = Some(error);
                        break;
                    }
                },
            }
        }
        let mut progress = lock_fresh(&self.shared.progress);
        if let Some(error) = unreachable {
            progress.remember(&identity, delivered);
            return Err(error);
        }
        // 永远发不了的人：别人都收到了就跳过他；不然一起算失败（谁都没收到时设置页的测试按钮要看到原因）
        if rejections.is_empty() && !gone.is_empty() && !delivered.is_empty() {
            tracing::warn!("{} 个接收人发不了，已跳过：{}", gone.len(), gone[0]);
        } else {
            rejections.append(&mut gone);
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

    /// 给一个人发；微信说模板不对（在测试号里删了）就重新挑一个再发一次
    fn send_to(
        &self,
        open_id: &str,
        message: &WeChatMpMessage,
        link: Option<&str>,
    ) -> Result<(), CallFailure> {
        let template_id = self.template_id().map_err(CallFailure::Other)?;
        let sent = self.call_with_token(|token| {
            self.post_template(token, &template_id, open_id, message, link)
        });
        match sent {
            Err(CallFailure::BadTemplate(_)) => {
                *lock_fresh(&self.shared.template) = None;
                let template_id = self.template_id().map_err(CallFailure::Other)?;
                self.call_with_token(|token| {
                    self.post_template(token, &template_id, open_id, message, link)
                })
            }
            other => other,
        }
    }

    /// 测试号里建好的模板（设置页显示在用哪个；发送时挑模板也用它）
    pub fn templates(&self) -> Result<Vec<WeChatMpTemplate>, NotifyError> {
        self.with_fresh_token(|token| self.template_list(token))
    }

    /// 在用的模板 ID；还没有就从测试号的模板里挑一个字段对得上的记下来
    fn template_id(&self) -> Result<String, NotifyError> {
        let mut template = lock_fresh(&self.shared.template);
        if let Some(id) = template.as_ref() {
            return Ok(id.clone());
        }
        let templates = self.templates()?;
        let Some(picked) = WeChatMpTemplate::pick(&templates) else {
            return Err(NotifyError::Misconfigured {
                reason: NO_TEMPLATE.into(),
            });
        };
        tracing::info!("微信公众号用模板「{}」（{}）", picked.title, picked.id);
        *template = Some(picked.id.clone());
        Ok(picked.id.clone())
    }

    fn template_list(&self, token: &str) -> Result<Vec<WeChatMpTemplate>, CallFailure> {
        let outcome = self
            .agent
            .get(format!("{}{TEMPLATES_PATH}", self.base))
            .query("access_token", token)
            .call();
        let text = reply_text(outcome).map_err(CallFailure::Other)?;
        let reply: TemplateList =
            serde_json::from_str(&text).map_err(|_| CallFailure::Other(unexpected_reply()))?;
        if reply.errcode != 0 {
            return Err(self.call_failure(reply.errcode, &reply.errmsg, token));
        }
        Ok(reply
            .template_list
            .into_iter()
            .map(|item| WeChatMpTemplate {
                id: item.template_id,
                title: item.title,
                content: item.content,
            })
            .collect())
    }

    /// 带缓存的 access_token 调一次接口；微信说 token 失效就换新的再调一次
    fn with_fresh_token<T>(
        &self,
        call: impl Fn(&str) -> Result<T, CallFailure>,
    ) -> Result<T, NotifyError> {
        self.call_with_token(call).map_err(CallFailure::into_error)
    }

    /// 同 [`Self::with_fresh_token`]，但留着失败的种类（发送时要认出模板不对）
    fn call_with_token<T>(
        &self,
        call: impl Fn(&str) -> Result<T, CallFailure>,
    ) -> Result<T, CallFailure> {
        let token = self
            .access_token(Refresh::IfNeeded)
            .map_err(CallFailure::Other)?;
        match call(&token) {
            Err(CallFailure::StaleToken(_)) => {
                let token = self
                    .access_token(Refresh::Force)
                    .map_err(CallFailure::Other)?;
                call(&token)
            }
            other => other,
        }
    }

    /// 微信回了 errcode：token 失效的单独标出来（要换新的重试）
    fn call_failure(&self, code: i64, errmsg: &str, token: &str) -> CallFailure {
        let error = self.refusal(code, errmsg, &[token]);
        if STALE_TOKEN_CODES.contains(&code) {
            CallFailure::StaleToken(error)
        } else if code == BAD_TEMPLATE_CODE {
            CallFailure::BadTemplate(error)
        } else if RECIPIENT_GONE_CODES.contains(&code) {
            CallFailure::RecipientGone(error)
        } else {
            CallFailure::Other(error)
        }
    }

    /// 微信回了 errcode：临时的问题当连不上（留到下一轮再发），别的算拒绝
    fn refusal(&self, code: i64, errmsg: &str, tokens: &[&str]) -> NotifyError {
        let reason = self.api_error(code, errmsg, tokens);
        if TRANSIENT_CODES.contains(&code) {
            NotifyError::Unreachable { reason }
        } else if CONFIG_CODES.contains(&code) {
            NotifyError::Misconfigured { reason }
        } else {
            NotifyError::Rejected { reason }
        }
    }

    /// 共用缓存里的 access_token；没有、快到期了或者要强制换新，就向微信要。
    /// 换的时候拿着锁：几处同时要 token 时只换一次
    fn access_token(&self, refresh: Refresh) -> Result<String, NotifyError> {
        let mut cached = lock_fresh(&self.shared.token);
        if refresh == Refresh::IfNeeded
            && let Some(token) = cached.as_ref()
            && Instant::now() < token.refresh_at
        {
            return Ok(token.value.clone());
        }
        let fetched = self.fetch_token(refresh)?;
        let value = fetched.value.clone();
        *cached = Some(fetched);
        Ok(value)
    }

    fn fetch_token(&self, refresh: Refresh) -> Result<CachedToken, NotifyError> {
        let request = StableTokenRequest {
            grant_type: "client_credential",
            appid: &self.app_id,
            secret: self.secret.as_str(),
            force_refresh: refresh == Refresh::Force,
        };
        let body = serde_json::to_string(&request).map_err(|_| NotifyError::Rejected {
            reason: "换 access_token 的请求没能编成 JSON".into(),
        })?;
        let outcome = self
            .agent
            .post(format!("{}{TOKEN_PATH}", self.base))
            .header("Content-Type", "application/json")
            .send(body.as_str());
        let text = reply_text(outcome)?;
        let reply: TokenReply = serde_json::from_str(&text).map_err(|_| unexpected_reply())?;
        if reply.errcode != 0 || reply.access_token.is_empty() {
            return Err(self.refusal(reply.errcode, &reply.errmsg, &[]));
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
        template_id: &str,
        open_id: &str,
        message: &WeChatMpMessage,
        link: Option<&str>,
    ) -> Result<(), CallFailure> {
        let data: BTreeMap<&'static str, FieldValue<'_>> = message
            .fields()
            .into_iter()
            .map(|(name, value)| (name, FieldValue { value }))
            .collect();
        let request = TemplateMessage {
            touser: open_id,
            template_id,
            url: link,
            data,
        };
        let body = serde_json::to_string(&request).map_err(|_| {
            CallFailure::Other(NotifyError::Rejected {
                reason: "微信模板消息没能编成 JSON".into(),
            })
        })?;
        let outcome = self
            .agent
            .post(format!("{}{SEND_PATH}", self.base))
            .query("access_token", token)
            .header("Content-Type", "application/json")
            .send(body.as_str());
        let text = reply_text(outcome).map_err(CallFailure::Other)?;
        let reply: SendReply =
            serde_json::from_str(&text).map_err(|_| CallFailure::Other(unexpected_reply()))?;
        if reply.errcode == 0 {
            return Ok(());
        }
        Err(self.call_failure(reply.errcode, &reply.errmsg, token))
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

/// 点消息打开哪个网页：新差评打开经营宝的评价页（只能到列表，经营宝没有单条评价的地址）；
/// 掉线、恢复、接口异常要回电脑上处理，测试消息不是真评价，都不给链接
fn review_link(alert: &Alert) -> Option<&'static str> {
    (alert.kind == AlertKind::NewBadReview && alert.review_key.is_some()).then_some(REVIEWS_PAGE)
}

/// 常见错误码的中文提示（设置页测试按钮、发件箱的失败原因里给人看）
fn errcode_hint(code: i64) -> Option<&'static str> {
    let hint = match code {
        -1 => "微信系统繁忙，稍后会自动重试",
        40001 | 40014 | 42001 => {
            "access_token 无效或已过期；一直这样的话请核对 appsecret 有没有重置过"
        }
        40013 => "程序里写死的测试号 appID 不对，需要换上正确的 appID 重新打包程序",
        40125 => {
            "程序里写死的测试号 appsecret 不对（可能在测试号页面被重置过），需要换上新的 appsecret 重新打包程序"
        }
        40164 => {
            "调用接口的 IP 不在白名单：测试号一般没有白名单，请核对填的是不是测试号的 appID / appsecret；正式公众号要在「基本配置 → IP 白名单」里加上本机的公网 IP"
        }
        40003 => "接收人 openid 不对，请到测试号页面的用户列表里复制",
        43004 => "接收人没有关注测试号，请让他用微信扫测试号页面上的二维码关注",
        40037 => "模板不存在（可能在测试号里删了），换用别的模板也没成功",
        47003 => "模板字段对不上，请照抄设置页里的模板内容新建模板",
        45009 => "今天调用接口的次数用完了，额度恢复后会自动补发",
        48001 => "这个公众号没有拉关注者列表的接口权限：测试号有；正式的订阅号要微信认证后才有",
        46004 => "微信说没有这个用户",
        _ => return None,
    };
    Some(hint)
}

/// 关注时间（Unix 秒）换成本地时间；没给（0）或不合法就是 None
fn subscribed_at(seconds: i64) -> Option<chrono::DateTime<Local>> {
    if seconds <= 0 {
        return None;
    }
    Local.timestamp_opt(seconds, 0).single()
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
    if status >= 500 {
        // 微信那边的网关、服务临时出错：留到下一轮再发，不记失败次数
        return Err(NotifyError::Unreachable {
            reason: format!("微信返回 HTTP {status}，稍后自动重试"),
        });
    }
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
    use rm_core::config::WeChatMpRecipient;
    use rm_core::notify::{AlertKind, WECHAT_MP_TEMPLATE, WeChatMpTemplate};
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
            self.target == "/cgi-bin/stable_token"
        }

        fn json(&self) -> serde_json::Value {
            serde_json::from_str(&self.body).unwrap()
        }

        fn touser(&self) -> String {
            self.json()["touser"].as_str().unwrap().to_string()
        }

        fn is_followers(&self) -> bool {
            self.target.starts_with("/cgi-bin/user/get?")
        }

        fn is_user_info(&self) -> bool {
            self.target.starts_with("/cgi-bin/user/info?")
        }

        /// 查询串里的一个参数
        fn query(&self, name: &str) -> Option<String> {
            let (_, query) = self.target.split_once('?')?;
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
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

    /// 名单里的人都收提醒
    fn notifier_at(base: String, open_ids: &[&str]) -> WeChatMpNotifier {
        let recipients: Vec<WeChatMpRecipient> = open_ids
            .iter()
            .map(|open_id| WeChatMpRecipient {
                open_id: (*open_id).to_string(),
                name: String::new(),
                enabled: true,
            })
            .collect();
        notifier_for(base, recipients)
    }

    fn notifier_for(base: String, recipients: Vec<WeChatMpRecipient>) -> WeChatMpNotifier {
        let config = WeChatMpConfig {
            enabled: true,
            app_id: APP_ID.into(),
            template_id: TEMPLATE_ID.into(),
            recipients,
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
        assert_eq!(received[0].method, "POST");
        assert_eq!(received[0].target, "/cgi-bin/stable_token");
        let request = received[0].json();
        assert_eq!(request["grant_type"], "client_credential");
        assert_eq!(request["appid"], APP_ID);
        assert_eq!(request["secret"], SECRET);
        assert_eq!(request["force_refresh"], false, "平时不强制换新");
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
    fn review_alert_links_to_reviews_page() {
        let fake = FakeWeChat::serve(happy);
        let alert = Alert::from_review(&review());
        assert_eq!(notifier(&fake, &[ALICE]).send(&alert), Ok(()));
        let received = fake.drain();
        assert_eq!(
            received[1].json()["url"],
            REVIEWS_PAGE,
            "点消息打开经营宝的评价页"
        );
    }

    #[test]
    fn system_alert_has_no_link() {
        let fake = FakeWeChat::serve(happy);
        assert_eq!(notifier(&fake, &[ALICE]).send(&login_lost()), Ok(()));
        let received = fake.drain();
        assert!(
            received[1].json().get("url").is_none(),
            "掉线要回电脑上处理，不给链接"
        );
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
        assert_eq!(targets[2], "/cgi-bin/stable_token", "{targets:?}");
        assert_eq!(
            received[2].json()["force_refresh"],
            true,
            "微信说失效了才强制换新"
        );
        assert!(targets[3].ends_with("access_token=TOKEN-2"), "{targets:?}");
    }

    /// 设置页每改一次都会重建 notifier，「推送微信」、发测试也各自新建：同一个测试号只换一次 token
    #[test]
    fn notifiers_share_token() {
        let fake = FakeWeChat::serve(happy);
        assert_eq!(notifier(&fake, &[ALICE]).send(&login_lost()), Ok(()));
        assert_eq!(
            notifier(&fake, &[ALICE]).send(&Alert::from_review(&review())),
            Ok(())
        );
        assert_eq!(token_requests(&fake.drain()), 1, "第二个沿用第一个换到的");
    }

    /// 发到一半时设置改了（渠道重建）：重试的新 notifier 仍然跳过已经收到的人
    #[test]
    fn rebuilt_notifier_keeps_partial_progress() {
        let mut bob_tries = 0;
        let fake = FakeWeChat::serve(move |received| {
            if received.is_token() {
                return token("TOKEN-1", 7200);
            }
            if received.touser() == BOB {
                bob_tries += 1;
                if bob_tries == 1 {
                    return errcode(45015, "response out of time limit");
                }
            }
            ok()
        });
        let alert = Alert::from_review(&review());
        assert!(notifier(&fake, &[ALICE, BOB]).send(&alert).is_err());
        fake.drain();
        assert_eq!(notifier(&fake, &[ALICE, BOB]).send(&alert), Ok(()));
        let retried: Vec<String> = fake
            .drain()
            .iter()
            .filter(|request| !request.is_token())
            .map(Received::touser)
            .collect();
        assert_eq!(retried, [BOB], "ALICE 已经收到，不再发");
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
                    return errcode(45015, "response out of time limit");
                }
            }
            ok()
        });
        let notifier = notifier(&fake, &[ALICE, BOB]);
        let alert = Alert::from_review(&review());
        let error = notifier.send(&alert).unwrap_err();
        assert!(matches!(error, NotifyError::Rejected { .. }), "{error:?}");
        assert!(error.to_string().contains("45015"), "{error}");
        assert_eq!(fake.drain().len(), 3);

        assert_eq!(notifier.send(&alert), Ok(()), "重试");
        let retried: Vec<String> = fake.drain().iter().map(Received::touser).collect();
        assert_eq!(retried, [BOB], "已经收到的人不再发");

        assert_eq!(notifier.send(&alert), Ok(()), "全发成功后忘掉进度");
        let again: Vec<String> = fake.drain().iter().map(Received::touser).collect();
        assert_eq!(again, [ALICE, BOB]);
    }

    #[test]
    fn errcode_has_hint_and_config_errors_pause() {
        let fake = FakeWeChat::serve(|_| errcode(40164, "invalid ip 1.2.3.4, not in whitelist"));
        let error = notifier(&fake, &[ALICE]).send(&login_lost()).unwrap_err();
        assert!(
            matches!(error, NotifyError::Misconfigured { .. }),
            "IP 白名单是配置问题：{error:?}"
        );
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

    /// 只回 token，发送一律回给定的应答
    fn sending_replies(reply: (u16, String)) -> FakeWeChat {
        FakeWeChat::serve(move |received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                reply.clone()
            }
        })
    }

    /// 微信系统繁忙（-1）是对方临时的问题：当连不上处理（下一轮再发、不记失败次数），不能耗光重试被放弃
    #[test]
    fn system_busy_waits_instead_of_counting() {
        let fake = sending_replies(errcode(-1, "system error"));
        let error = notifier(&fake, &[ALICE])
            .send(&Alert::from_review(&review()))
            .unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    /// 微信网关 5xx 同上
    #[test]
    fn server_error_waits_instead_of_counting() {
        let fake = sending_replies((502, "bad gateway".into()));
        let error = notifier(&fake, &[ALICE])
            .send(&Alert::from_review(&review()))
            .unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    /// 当天接口额度用完（45009）：等额度恢复再发，不能放弃
    #[test]
    fn quota_exhausted_waits_instead_of_counting() {
        let fake = sending_replies(errcode(45009, "reach max api daily quota limit"));
        let error = notifier(&fake, &[ALICE])
            .send(&Alert::from_review(&review()))
            .unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    /// 多个接收人里有人取关（43004）：其他人照常收到，这条算发成功，不能因为他重试到放弃
    #[test]
    fn unfollowed_recipient_does_not_fail_the_alert() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if received.touser() == BOB {
                errcode(43004, "require subscribe")
            } else {
                ok()
            }
        });
        assert_eq!(
            notifier(&fake, &[ALICE, BOB]).send(&Alert::from_review(&review())),
            Ok(())
        );
    }

    /// appsecret 不对（测试号页面重置过）：配置问题，暂停这个渠道、提示怎么办，不算一次失败
    #[test]
    fn bad_appsecret_pauses_channel() {
        let fake = FakeWeChat::serve(|_| errcode(40125, "invalid appsecret"));
        let error = notifier(&fake, &[ALICE])
            .send(&Alert::from_review(&review()))
            .unwrap_err();
        assert!(
            matches!(&error, NotifyError::Misconfigured { reason } if reason.contains("appsecret")),
            "{error:?}"
        );
    }

    fn http_failure() -> NotifyError {
        let fake = FakeWeChat::serve(|_| (404, "oops".into()));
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
        assert!(error.to_string().contains("404"), "{error}");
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
    fn sends_only_to_receiving_recipients() {
        let fake = FakeWeChat::serve(happy);
        let recipients = vec![
            WeChatMpRecipient {
                open_id: ALICE.into(),
                name: "店长".into(),
                enabled: false,
            },
            WeChatMpRecipient {
                open_id: BOB.into(),
                name: String::new(),
                enabled: true,
            },
        ];
        let notifier = notifier_for(fake.base.clone(), recipients);
        assert_eq!(notifier.send(&login_lost()), Ok(()));
        let sent_to: Vec<String> = fake
            .drain()
            .iter()
            .filter(|request| !request.is_token())
            .map(Received::touser)
            .collect();
        assert_eq!(sent_to, [BOB], "没开「接收提醒」的人不发");
    }

    const CAROL: &str = "o6_carol_000000000000000000";
    /// 2026-12-09 17:58:53（北京时间）
    const SUBSCRIBED_AT: i64 = 1_796_810_333;

    fn followers_page(open_ids: &[&str], total: usize, next_openid: &str) -> (u16, String) {
        let data = if open_ids.is_empty() {
            String::new()
        } else {
            let quoted: Vec<String> = open_ids.iter().map(|id| format!("\"{id}\"")).collect();
            format!(r#""data":{{"openid":[{}]}},"#, quoted.join(","))
        };
        (
            200,
            format!(
                r#"{{"total":{total},"count":{},{data}"next_openid":"{next_openid}"}}"#,
                open_ids.len()
            ),
        )
    }

    fn user_info(open_id: &str, subscribe: u8, subscribe_time: i64) -> (u16, String) {
        (
            200,
            format!(
                r#"{{"subscribe":{subscribe},"openid":"{open_id}","nickname":"","subscribe_time":{subscribe_time},"remark":""}}"#
            ),
        )
    }

    fn local(seconds: i64) -> Option<chrono::DateTime<Local>> {
        Local.timestamp_opt(seconds, 0).single()
    }

    #[test]
    fn followers_walk_pages_and_read_subscribe_time() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                return token("TOKEN-1", 7200);
            }
            if received.is_followers() {
                return match received.query("next_openid").as_deref() {
                    None => followers_page(&[ALICE, BOB], 3, BOB),
                    Some(BOB) => followers_page(&[CAROL], 3, CAROL),
                    Some(_) => followers_page(&[], 3, ""),
                };
            }
            match received.query("openid").as_deref() {
                Some(ALICE) => user_info(ALICE, 1, SUBSCRIBED_AT),
                Some(BOB) => user_info(BOB, 0, 0),
                _ => user_info(CAROL, 1, SUBSCRIBED_AT + 60),
            }
        });
        let followers = notifier(&fake, &[]).followers().unwrap();
        assert_eq!(
            followers,
            [
                WeChatMpFollower {
                    open_id: ALICE.into(),
                    subscribed_at: local(SUBSCRIBED_AT),
                },
                WeChatMpFollower {
                    open_id: CAROL.into(),
                    subscribed_at: local(SUBSCRIBED_AT + 60),
                },
            ],
            "subscribe=0 的人跳过"
        );
        let received = fake.drain();
        assert_eq!(token_requests(&received), 1, "共用一个 token");
        let pages: Vec<&Received> = received.iter().filter(|r| r.is_followers()).collect();
        assert_eq!(pages.len(), 2, "拉够 total 就停：{received:?}");
        assert_eq!(pages[0].query("access_token").as_deref(), Some("TOKEN-1"));
        assert_eq!(
            pages[0].query("next_openid"),
            None,
            "第一页不带 next_openid"
        );
        assert_eq!(pages[1].query("next_openid").as_deref(), Some(BOB));
        let infos: Vec<&Received> = received.iter().filter(|r| r.is_user_info()).collect();
        assert_eq!(infos.len(), 3);
        assert!(infos.iter().all(|info| info.method == "GET"));
        assert_eq!(infos[0].query("lang").as_deref(), Some("zh_CN"));
    }

    #[test]
    fn followers_stop_at_empty_page() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if !received.is_followers() {
                user_info(ALICE, 1, SUBSCRIBED_AT)
            } else if received.query("next_openid").is_none() {
                // total 不可信时，靠空页（没有 data 字段）停下
                followers_page(&[ALICE], 0, ALICE)
            } else {
                followers_page(&[], 0, "")
            }
        });
        let followers = notifier(&fake, &[]).followers().unwrap();
        assert_eq!(followers.len(), 1, "{followers:?}");
        let received = fake.drain();
        assert_eq!(received.iter().filter(|r| r.is_followers()).count(), 2);
        assert_eq!(received.iter().filter(|r| r.is_user_info()).count(), 1);
    }

    #[test]
    fn no_followers_is_empty() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                followers_page(&[], 0, "")
            }
        });
        assert_eq!(notifier(&fake, &[]).followers(), Ok(Vec::new()));
        assert_eq!(fake.drain().len(), 2);
    }

    #[test]
    fn followers_refresh_stale_token_once() {
        let mut issued = 0;
        let fake = FakeWeChat::serve(move |received| {
            if received.is_token() {
                issued += 1;
                return token(&format!("TOKEN-{issued}"), 7200);
            }
            if received.target.contains("access_token=TOKEN-1") {
                return errcode(40001, "invalid credential");
            }
            if received.is_followers() {
                followers_page(&[ALICE], 1, ALICE)
            } else {
                user_info(ALICE, 1, SUBSCRIBED_AT)
            }
        });
        let followers = notifier(&fake, &[]).followers().unwrap();
        assert_eq!(followers.len(), 1);
        assert_eq!(token_requests(&fake.drain()), 2);
    }

    #[test]
    fn followers_error_has_hint_and_hides_credentials() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                errcode(48001, &format!("api unauthorized TOKEN-1 {SECRET}"))
            }
        });
        let error = notifier(&fake, &[]).followers().unwrap_err();
        assert!(
            matches!(error, NotifyError::Misconfigured { .. }),
            "没有接口权限是配置问题：{error:?}"
        );
        let text = error.to_string();
        assert!(text.contains("48001") && text.contains("权限"), "{text}");
        assert!(
            !text.contains(SECRET) && !text.contains("TOKEN-1"),
            "{text}"
        );

        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                errcode(99999, &format!("weird TOKEN-1 {SECRET}"))
            }
        });
        let text = notifier(&fake, &[]).followers().unwrap_err().to_string();
        assert!(text.contains("99999"), "{text}");
        assert!(
            !text.contains(SECRET) && !text.contains("TOKEN-1"),
            "{text}"
        );
    }

    #[test]
    fn followers_unreachable_is_unreachable() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let error = notifier_at(format!("http://127.0.0.1:{port}"), &[])
            .followers()
            .unwrap_err();
        assert!(
            matches!(error, NotifyError::Unreachable { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn user_info_rejection_keeps_follower_without_time() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if received.is_followers() {
                followers_page(&[ALICE, BOB], 2, BOB)
            } else if received.query("openid").as_deref() == Some(ALICE) {
                errcode(40003, "invalid openid")
            } else {
                user_info(BOB, 1, SUBSCRIBED_AT)
            }
        });
        let followers = notifier(&fake, &[]).followers().unwrap();
        assert_eq!(
            followers,
            [
                WeChatMpFollower {
                    open_id: ALICE.into(),
                    subscribed_at: None,
                },
                WeChatMpFollower {
                    open_id: BOB.into(),
                    subscribed_at: local(SUBSCRIBED_AT),
                },
            ],
            "查不到关注时间也照样列出来"
        );
    }

    fn is_templates(received: &Received) -> bool {
        received
            .target
            .starts_with("/cgi-bin/template/get_all_private_template?")
    }

    /// 测试号里的模板列表应答：（模板 ID，模板内容）
    fn template_list(templates: &[(&str, &str)]) -> (u16, String) {
        let list: Vec<serde_json::Value> = templates
            .iter()
            .map(|(id, content)| {
                serde_json::json!({
                    "template_id": id, "title": "测试", "content": content,
                    "primary_industry": "", "deputy_industry": "", "example": ""
                })
            })
            .collect();
        (
            200,
            serde_json::json!({ "template_list": list }).to_string(),
        )
    }

    /// 配置里没写模板 ID、ALICE 收提醒
    fn notifier_without_template(fake: &FakeWeChat) -> WeChatMpNotifier {
        let config = WeChatMpConfig {
            enabled: true,
            app_id: APP_ID.into(),
            template_id: String::new(),
            recipients: vec![WeChatMpRecipient {
                open_id: ALICE.into(),
                name: String::new(),
                enabled: true,
            }],
        };
        WeChatMpNotifier::with_base(fake.base.clone(), &config, &SECRET.parse().unwrap())
    }

    fn posted_template_ids(received: &[Received]) -> Vec<String> {
        received
            .iter()
            .filter(|request| request.method == "POST" && !request.is_token())
            .map(|request| request.json()["template_id"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn templates_are_listed() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else {
                template_list(&[("t1", "{{first.DATA}}"), ("t2", WECHAT_MP_TEMPLATE)])
            }
        });
        let templates = notifier(&fake, &[]).templates().unwrap();
        assert_eq!(templates.len(), 2);
        assert_eq!(
            templates[1],
            WeChatMpTemplate {
                id: "t2".into(),
                title: "测试".into(),
                content: WECHAT_MP_TEMPLATE.into(),
            }
        );
    }

    #[test]
    fn empty_template_id_picks_fitting_template_once() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if is_templates(received) {
                template_list(&[("other", "{{first.DATA}}"), ("good", WECHAT_MP_TEMPLATE)])
            } else {
                ok()
            }
        });
        let notifier = notifier_without_template(&fake);
        assert_eq!(notifier.send(&Alert::from_review(&review())), Ok(()));
        assert_eq!(notifier.send(&login_lost()), Ok(()));
        let received = fake.drain();
        assert_eq!(posted_template_ids(&received), ["good", "good"]);
        assert_eq!(
            received
                .iter()
                .filter(|request| is_templates(request))
                .count(),
            1,
            "挑过一次就记住"
        );
    }

    #[test]
    fn deleted_template_is_picked_again() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if is_templates(received) {
                template_list(&[("new", WECHAT_MP_TEMPLATE)])
            } else if received.json()["template_id"] == TEMPLATE_ID {
                errcode(40037, "invalid template_id")
            } else {
                ok()
            }
        });
        assert_eq!(notifier(&fake, &[ALICE]).send(&login_lost()), Ok(()));
        assert_eq!(
            posted_template_ids(&fake.drain()),
            [TEMPLATE_ID, "new"],
            "模板被删了就重新挑、再发一次"
        );
    }

    #[test]
    fn no_fitting_template_is_rejected_with_hint() {
        let fake = FakeWeChat::serve(|received| {
            if received.is_token() {
                token("TOKEN-1", 7200)
            } else if is_templates(received) {
                template_list(&[("other", "{{first.DATA}}")])
            } else {
                ok()
            }
        });
        let error = notifier_without_template(&fake)
            .send(&login_lost())
            .unwrap_err();
        assert!(
            matches!(&error, NotifyError::Misconfigured { reason } if reason.contains("新增模板")),
            "{error:?}"
        );
        assert!(
            posted_template_ids(&fake.drain()).is_empty(),
            "没有模板就不发"
        );
    }

    #[test]
    fn id_is_wechat_mp() {
        let notifier = notifier_at("http://127.0.0.1:1".into(), &[ALICE]);
        assert_eq!(notifier.id(), "wechat_mp");
    }
}
