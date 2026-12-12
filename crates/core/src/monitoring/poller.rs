//! 轮询状态机：(门店列表) → 各平台评价列表（翻页）→ 入库 → 推送。正常一轮只有这几个请求。
//!
//! 请求经 [`ReviewSource`] 发出（带上登录凭据），回音由宿主定时调 [`Poller::pump`] 时取回处理。
//! 不碰网页：网页只用来登录，登录完宿主把 cookie 交给 [`Poller::set_credentials`]，之后就可以关掉网页。
//! 掉线判断：列表 / 门店明说没登录（[`SourceError::LoginLost`]）就是掉线；回了别的怪东西，再带着 cookie
//! 问一次登录还在不在，答不上来才算登录失效。掉线后只慢慢探测登录，等用户重新登录。
use super::cookie_update::CookieUpdate;
use super::credentials::Credentials;
use super::login::Login;
use super::review_source::{
    RequestId, ReviewSource, SourceData, SourceError, SourceReply, SourceRequest, UnexpectedReason,
};
use super::review_store::{IngestMode, ReviewStore};
use super::schedule::{backoff, next_delay};
use super::secret_store::SecretStore;
use super::store_id::StoreId;
use crate::config::Config;
use crate::diagnostics;
use crate::notify::{Alert, AlertKind, ChannelHealth, DeliveryRunner, Dispatcher, InlineRunner};
use crate::reviews::{Platform, TimeRange};
use chrono::{DateTime, Local, TimeZone};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const PAGE_SIZE: u32 = 20;
/// 到了「每平台最多翻页」但这一页还有没见过的评价时，最多翻到第几页（和设置页里这一项的上限一样）
const HARD_MAX_PAGES: u32 = 50;
const REPLY_TIMEOUT: Duration = Duration::from_secs(20);
const API_ALERT_AFTER: u32 = 3;
const API_ALERT_DEDUPE_MS: i64 = 6 * 3_600_000;
/// 掉线后，刚交来新 cookie 的这段时间里勤快地探测（登录跳转要几秒到十几秒）
const LOGIN_PROBE_FAST: Duration = Duration::from_secs(15);
const LOGIN_FAST_WINDOW: Duration = Duration::from_secs(180);
/// 之后就放慢：没人登录时别拿着失效的 cookie 一直敲接口
const LOGIN_PROBE_SLOW: Duration = Duration::from_secs(300);
const FLUSH_EVERY: Duration = Duration::from_secs(60);
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(3);
/// state 表里记「已经发过需要重新登录」，空串表示没有
const LOGIN_LOST_KEY: &str = "login_lost_notified";
/// LOGIN_LOST_KEY 的特殊值：用户主动退出登录（不算掉线，不提醒，重新登录也不发「已恢复」）
const MANUAL_LOGOUT: &str = "manual";

#[derive(Debug, Clone)]
pub struct Status {
    pub login: Login,
    pub busy: bool,
    pub last_ok: Option<DateTime<Local>>,
    pub next_at: Option<Instant>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Whoami,
    Pois,
    List {
        platform: Platform,
        store: StoreId,
        page: u32,
    },
}

struct Waiting {
    request_id: RequestId,
    step: Step,
    deadline: Instant,
}

/// 列表 / 门店接口出了看不懂的错，等 whoami 确认登录还在时按这个记失败
struct PendingFailure {
    kind: String,
    detail: String,
}

struct Cycle {
    started_ms: i64,
    window: TimeRange,
    mode: IngestMode,
    steps: VecDeque<Step>,
    waiting: Option<Waiting>,
    gap_until: Instant,
    new_bad: u32,
    /// 正在用 whoami 确认是不是掉线；登录还在就按这个记失败
    verify: Option<PendingFailure>,
}

enum State {
    Idle {
        next: Instant,
    },
    Running(Cycle),
    LoginLost {
        next_probe: Instant,
        /// 正在等回音的那个探测请求的编号
        probe: Option<RequestId>,
    },
}

pub struct Poller {
    config: Config,
    pub store: Box<dyn ReviewStore>,
    /// 登录凭据存在这里（Windows 上加密）
    secrets: Box<dyn SecretStore>,
    dispatcher: Dispatcher,
    rng: StdRng,
    state: State,
    failures: u32,
    /// 请求编号的计数器
    request_counter: u64,
    last_flush: Instant,
    /// 谁来发：默认就在 pump 的线程上发，电脑版换成后台线程（[`Self::set_delivery_runner`]）
    runner: Box<dyn DeliveryRunner>,
    /// 有一批交给 runner 了，还没取回结果
    delivering: bool,
    /// 要发：上一批还在路上、或者刚入队了系统消息。下一拍就发
    flush_requested: bool,
    /// 因为配置不对暂停了的渠道和原因：显示在横幅上，这个渠道发出去一条就清掉
    channel_problems: BTreeMap<&'static str, String>,
    /// 放弃发送的条数（界面上提示）：推送结果记回发件箱后重算，不用每一拍都查库
    gave_up: u32,
    credentials: Credentials,
    /// 上次交来新 cookie 的时间（掉线探测据此决定快慢）
    credentials_at: Option<Instant>,
    pub status: Status,
    /// 列表有变化，界面需要刷新
    pub list_dirty: bool,
    /// 需要用户处理（掉线），界面应切到登录页
    pub attention: bool,
}

/// state 表里存成十进制文本的数字，没有或读不出来返回 None
fn state_number(store: &dyn ReviewStore, key: &str) -> Option<i64> {
    let text = store.get_state(key).ok().flatten()?;
    text.parse().ok()
}

impl Poller {
    #[must_use]
    pub fn new(
        config: Config,
        mut store: Box<dyn ReviewStore>,
        secrets: Box<dyn SecretStore>,
        dispatcher: Dispatcher,
        now: Instant,
    ) -> Self {
        // 按当前阈值重新标记一次：配置文件可能被直接改过，或升级换了判定。列表和推送都认库里的标记，
        // 不重标就会出现「配置写的是 5 星，列表和推送却还按旧阈值」
        if let Err(e) = store.reclassify(&config.rules()) {
            tracing::warn!("启动时重新标记失败: {}", diagnostics::error_chain(&e));
        }
        let gave_up = store.gave_up_count().unwrap_or(0);
        let last_ok = state_number(store.as_ref(), "last_success")
            .and_then(|ms| Local.timestamp_millis_opt(ms).single());
        // 读不出来就当没登录过：重新登录即可
        let credentials = match secrets.load_credentials() {
            Ok(credentials) => credentials.unwrap_or_default(),
            Err(e) => {
                tracing::error!("读取登录 cookie 失败: {}", diagnostics::error_chain(&e));
                Credentials::default()
            }
        };
        Self {
            config,
            store,
            secrets,
            dispatcher,
            rng: StdRng::from_os_rng(),
            state: State::Idle {
                next: now + FIRST_CHECK_DELAY,
            },
            failures: 0,
            request_counter: 0,
            last_flush: now,
            runner: Box::new(InlineRunner::default()),
            delivering: false,
            flush_requested: false,
            channel_problems: BTreeMap::new(),
            gave_up,
            credentials,
            credentials_at: None,
            status: Status {
                login: Login::Unknown,
                busy: false,
                last_ok,
                next_at: Some(now + FIRST_CHECK_DELAY),
                message: "正在启动…".into(),
            },
            list_dirty: true,
            attention: false,
        }
    }

    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    #[must_use]
    pub fn has_credentials(&self) -> bool {
        !self.credentials.is_empty()
    }

    /// 当前的登录 cookie（评价页自己发查询时拿一份去用）
    #[must_use]
    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    /// 宿主从登录网页里取到了 cookie（`a=1; b=2` 形式，要含 httpOnly 的）和网页的 UA。
    /// 掉线状态下会马上用它探测一次；返回 false 表示是空的、没收下。
    pub fn set_credentials(&mut self, cookie_header: &str, user_agent: &str, now: Instant) -> bool {
        let mut credentials = Credentials::from_header(cookie_header, user_agent);
        if credentials.is_empty() {
            return false;
        }
        if credentials.user_agent.is_empty() {
            credentials.user_agent = self.credentials.user_agent.clone();
        }
        if credentials != self.credentials {
            tracing::info!("收到登录 cookie {} 个", credentials.cookies.len());
            let new_session = credentials.session() != self.credentials.session();
            self.credentials = credentials;
            self.save_credentials();
            if new_session {
                self.forget_store_ids(now);
            }
        }
        self.credentials_at = Some(now);
        if let State::LoginLost { next_probe, probe } = &mut self.state {
            *next_probe = now;
            *probe = None;
        }
        true
    }

    /// 重新登录过，可能换了账号：缓存的门店作废，下一轮重新取。
    /// 正在跑的一轮用的是旧账号，也作废，马上重来
    fn forget_store_ids(&mut self, now: Instant) {
        if let Err(e) = self.store.set_cached_store_ids(&[]) {
            tracing::error!("清门店缓存失败: {}", diagnostics::error_chain(&e));
        }
        if matches!(self.state, State::Running(_)) {
            self.schedule_next(now, Duration::ZERO);
        }
    }

    /// 空的凭据 = 清掉保存的
    fn save_credentials(&mut self) {
        if let Err(e) = self.secrets.save_credentials(&self.credentials) {
            tracing::error!("保存登录 cookie 失败: {}", diagnostics::error_chain(&e));
        }
    }

    /// 应用新配置（已校验）。阈值变化会重新标记列表；检查频率变了才按新间隔重新排下一轮
    /// （设置页改动马上存，别的设置改了不该把下一轮往后推）。
    pub fn set_config(&mut self, config: Config, dispatcher: Dispatcher, now: Instant) {
        let reschedule = config.poll != self.config.poll;
        if config.rules() != self.config.rules() {
            if let Err(e) = self.store.reclassify(&config.rules()) {
                tracing::warn!("重新标记失败: {}", diagnostics::error_chain(&e));
            }
            self.list_dirty = true;
        }
        self.config = config;
        self.dispatcher = dispatcher;
        // 关掉的渠道不再提示它的配置问题
        let ids = self.dispatcher.ids();
        self.channel_problems.retain(|id, _| ids.contains(id));
        if !reschedule {
            return;
        }
        if let State::Idle { next } = &mut self.state {
            *next = now
                + next_delay(
                    self.config.poll.interval_minutes,
                    self.config.poll.jitter_percent,
                    &mut self.rng,
                );
            self.status.next_at = Some(*next);
        }
    }

    pub fn check_now(&mut self, now: Instant) {
        match &mut self.state {
            State::Idle { next } => {
                *next = now;
            }
            State::LoginLost { next_probe, probe } => {
                *next_probe = now;
                *probe = None;
            }
            State::Running(_) => {}
        }
    }

    /// 用户主动退出登录：丢掉保存的 cookie（网页里的由宿主清），监控暂停到重新登录；不发任何提醒。
    pub fn logout(&mut self, now: Instant, _now_ms: i64) {
        let _ = self.store.set_state(LOGIN_LOST_KEY, MANUAL_LOGOUT);
        self.credentials = Credentials::default();
        self.credentials_at = None;
        self.save_credentials();
        self.state = State::LoginLost {
            next_probe: now + LOGIN_PROBE_SLOW,
            probe: None,
        };
        self.failures = 0;
        self.status.login = Login::Out;
        self.status.busy = false;
        self.status.next_at = None;
        self.status.message = "已退出登录，登录后继续监控".into();
        self.attention = true;
    }

    fn next_request_id(&mut self) -> RequestId {
        self.request_counter += 1;
        RequestId(self.request_counter)
    }

    fn probe_every(&self, now: Instant) -> Duration {
        match self.credentials_at {
            Some(at) if now.saturating_duration_since(at) < LOGIN_FAST_WINDOW => LOGIN_PROBE_FAST,
            _ => LOGIN_PROBE_SLOW,
        }
    }

    /// 换掉「发」这一步的执行者（启动时调一次）：电脑版放到后台线程上发，界面不卡
    pub fn set_delivery_runner(&mut self, runner: Box<dyn DeliveryRunner>) {
        self.runner = runner;
    }

    /// 因为配置不对暂停了的渠道：(渠道 id, 原因)
    pub fn channel_problems(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.channel_problems
            .iter()
            .map(|(id, reason)| (*id, reason.as_str()))
    }

    /// 放弃发送的条数
    #[must_use]
    pub fn gave_up_count(&self) -> u32 {
        self.gave_up
    }

    /// 宿主在主循环里定时调：先处理已经回来的回音，再看要不要发下一个请求（到点开新一轮、超时、掉线探测）
    pub fn pump(&mut self, source: &dyn ReviewSource, now: Instant, now_ms: i64) {
        for reply in source.drain() {
            self.on_reply(&reply, now, now_ms);
        }
        self.tick(source, now, now_ms);
    }

    /// 接口续发的 cookie 记下来，和浏览器一样；有变化就存库。
    /// 手上没有凭据（还没登录、刚退出登录）时不收：那是退出前发出的请求晚到的回音
    pub fn apply_cookie_updates(&mut self, updates: &[CookieUpdate]) {
        if updates.is_empty() || self.credentials.is_empty() {
            return;
        }
        let mut changed = false;
        for update in updates {
            changed |= self.credentials.apply(update);
        }
        if changed {
            self.save_credentials();
        }
    }

    fn tick(&mut self, source: &dyn ReviewSource, now: Instant, now_ms: i64) {
        self.collect_delivery(now_ms);
        if self.flush_requested || now.duration_since(self.last_flush) >= FLUSH_EVERY {
            self.flush(now, now_ms);
        }
        match &mut self.state {
            State::Idle { next } => {
                if now >= *next {
                    self.start_cycle(now, now_ms);
                }
            }
            State::LoginLost { next_probe, probe } => {
                // 没有 cookie 就没什么可探测的，等宿主交来
                if !self.credentials.is_empty() && now >= *next_probe {
                    if probe.is_none() {
                        let every = self.probe_every(now);
                        let request_id = self.next_request_id();
                        if let State::LoginLost { next_probe, probe } = &mut self.state {
                            *probe = Some(request_id);
                            *next_probe = now + every;
                        }
                        source.submit(request_id, SourceRequest::CheckLogin, &self.credentials);
                    } else if let State::LoginLost { probe, .. } = &mut self.state {
                        // 上一次探测没有回音，清掉，下一拍重来
                        *probe = None;
                    }
                }
            }
            State::Running(_) => {}
        }
        // 运行中：超时 / 发下一步
        let mut timed_out = false;
        let mut to_send: Option<Step> = None;
        if let State::Running(cycle) = &mut self.state {
            if let Some(waiting) = &cycle.waiting {
                if now >= waiting.deadline {
                    timed_out = true;
                }
            } else if now >= cycle.gap_until
                && let Some(step) = cycle.steps.pop_front()
            {
                to_send = Some(step);
            }
        }
        if timed_out {
            self.fail(now, now_ms, "timeout", "接口没有响应（超时）");
            return;
        }
        if let Some(step) = to_send {
            let request_id = self.next_request_id();
            let request = self.request_for(&step);
            if let State::Running(cycle) = &mut self.state {
                cycle.waiting = Some(Waiting {
                    request_id,
                    step,
                    deadline: now + REPLY_TIMEOUT,
                });
            }
            source.submit(request_id, request, &self.credentials);
        } else if let State::Running(cycle) = &self.state
            && cycle.waiting.is_none()
            && cycle.steps.is_empty()
            && now >= cycle.gap_until
        {
            self.finish_ok(now, now_ms);
        }
    }

    fn request_for(&self, step: &Step) -> SourceRequest {
        match step {
            Step::Whoami => SourceRequest::CheckLogin,
            Step::Pois => SourceRequest::ListStores,
            Step::List {
                platform,
                store,
                page,
            } => {
                let window = match &self.state {
                    State::Running(cycle) => cycle.window,
                    State::Idle { .. } | State::LoginLost { .. } => TimeRange {
                        start_ms: 0,
                        end_ms: 0,
                    },
                };
                SourceRequest::ListReviews {
                    platform: *platform,
                    store: store.clone(),
                    window,
                    page: *page,
                }
            }
        }
    }

    /// 上一次取到的门店（评价页查询用第一家）
    #[must_use]
    pub fn cached_store_ids(&self) -> Vec<StoreId> {
        self.store.cached_store_ids().unwrap_or_default()
    }

    fn list_steps(&self, stores: &[StoreId]) -> Vec<Step> {
        let mut steps = Vec::new();
        for platform in Platform::ALL {
            if !self.config.rules.platforms.contains(&platform) {
                continue;
            }
            for store in stores {
                steps.push(Step::List {
                    platform,
                    store: store.clone(),
                    page: 1,
                });
            }
        }
        steps
    }

    fn start_cycle(&mut self, now: Instant, now_ms: i64) {
        if self.credentials.is_empty() {
            // 还没登录过（新装、升级后第一次、主动退出后）：直接等登录，不算掉线
            self.enter_login_lost(now, now_ms);
            return;
        }
        let poll = &self.config.poll;
        let window = TimeRange::poll_window(
            state_number(self.store.as_ref(), "last_success"),
            now_ms,
            poll.overlap_minutes,
            poll.first_run_lookback_hours,
        );
        let initialized = self.store.get_state("initialized").ok().flatten().is_some();
        let mode = if !initialized && !self.config.rules.alert_existing_on_first_run {
            IngestMode::Baseline
        } else {
            IngestMode::Alert
        };
        // 不再每轮先问 whoami：列表接口没登录时自己会说（401 / 「您尚未登录」），出了别的怪错再问。每轮少一个请求
        let mut steps = VecDeque::new();
        let stores = self.cached_store_ids();
        if stores.is_empty() {
            steps.push_back(Step::Pois);
        } else {
            steps.extend(self.list_steps(&stores));
        }
        self.state = State::Running(Cycle {
            started_ms: now_ms,
            window,
            mode,
            steps,
            waiting: None,
            gap_until: now,
            new_bad: 0,
            verify: None,
        });
        self.status.busy = true;
        self.status.next_at = None;
        self.status.message = "正在检查…".into();
    }

    fn on_reply(&mut self, reply: &SourceReply, now: Instant, now_ms: i64) {
        // 不论是哪个请求的回音（过期的也算），续发的 cookie 都记下
        self.apply_cookie_updates(&reply.cookie_updates);
        // 掉线状态下的探测回音
        if let State::LoginLost { probe, .. } = &mut self.state {
            if *probe == Some(reply.id) {
                *probe = None;
                if reply.outcome == Ok(SourceData::LoggedIn) {
                    self.login_restored(now, now_ms);
                }
            }
            return;
        }
        let State::Running(cycle) = &mut self.state else {
            return;
        };
        let Some(waiting) = &cycle.waiting else {
            return;
        };
        if reply.id != waiting.request_id {
            return;
        }
        let step = waiting.step.clone();
        cycle.waiting = None;
        cycle.gap_until = now + Duration::from_millis(self.rng.random_range(1000..=3000));

        match &reply.outcome {
            Err(SourceError::Timeout) => {
                self.fail(now, now_ms, "timeout", "接口没有响应（超时）");
                return;
            }
            Err(SourceError::Network) => {
                self.fail(now, now_ms, "network", "连不上经营宝（网络错误）");
                return;
            }
            Ok(_) | Err(SourceError::LoginLost | SourceError::Unexpected { .. }) => {}
        }
        match step {
            Step::Whoami => {
                if reply.outcome != Ok(SourceData::LoggedIn) {
                    self.enter_login_lost(now, now_ms);
                    return;
                }
                self.status.login = Login::In;
                self.settle_login_lost(now_ms);
                // 登录还在：刚才那个错就是接口本身的问题
                let pending = match &mut self.state {
                    State::Running(cycle) => cycle.verify.take(),
                    State::Idle { .. } | State::LoginLost { .. } => None,
                };
                if let Some(pending) = pending {
                    self.fail(now, now_ms, &pending.kind, &pending.detail);
                }
            }
            Step::Pois => match &reply.outcome {
                Ok(SourceData::Stores(stores)) if !stores.is_empty() => {
                    let _ = self.store.set_cached_store_ids(stores);
                    let steps = self.list_steps(stores);
                    if let State::Running(cycle) = &mut self.state {
                        cycle.steps.extend(steps);
                    }
                }
                Err(SourceError::LoginLost) => self.enter_login_lost(now, now_ms),
                _ => self.step_failed(now, now_ms, "pois", "没取到门店列表".into()),
            },
            Step::List {
                platform,
                store,
                page,
            } => {
                let parsed = match &reply.outcome {
                    Ok(SourceData::Reviews(parsed)) => parsed,
                    Err(SourceError::LoginLost) => {
                        self.enter_login_lost(now, now_ms);
                        return;
                    }
                    Err(SourceError::Unexpected { reason, detail }) => {
                        let detail = format!("{} {detail}", platform.label());
                        self.step_failed(now, now_ms, reason.as_str(), detail);
                        return;
                    }
                    Ok(SourceData::LoggedIn | SourceData::LoggedOut | SourceData::Stores(_))
                    | Err(SourceError::Timeout | SourceError::Network) => {
                        let detail = format!("{} 评价接口：返回了意外的数据", platform.label());
                        self.step_failed(now, now_ms, UnexpectedReason::Shape.as_str(), detail);
                        return;
                    }
                };
                // 拿到了正常数据，登录当然还在（掉线后恢复的「已恢复」也在这里补发）
                self.status.login = Login::In;
                self.settle_login_lost(now_ms);
                let rules = self.config.rules();
                let ids = self.dispatcher.ids();
                // 这一页里有库里还没有的评价：到了翻页上限也接着翻（见下面）
                let unseen = parsed
                    .reviews
                    .iter()
                    .any(|review| matches!(self.store.get_review(&review.key), Ok(None)));
                let State::Running(cycle) = &mut self.state else {
                    return;
                };
                match self
                    .store
                    .ingest(&parsed.reviews, &rules, &ids, cycle.mode, now_ms)
                {
                    Ok(fresh) => {
                        if cycle.mode == IngestMode::Alert {
                            cycle.new_bad += fresh.len() as u32;
                        }
                    }
                    Err(e) => tracing::error!("入库失败: {}", diagnostics::error_chain(&e)),
                }
                self.list_dirty = true;
                let more = page * PAGE_SIZE < parsed.total && !parsed.reviews.is_empty();
                // 到了「每平台最多翻页」但这一页还有没见过的评价：两轮之间来的新评价多，接着翻。
                // 不然最旧的那些一直排在翻不到的位置，等滑出回看窗口就永远丢了
                let next = page < self.config.poll.max_pages || (unseen && page < HARD_MAX_PAGES);
                if more && unseen && !next {
                    tracing::warn!(
                        "{} 新评价超过 {page} 页还没翻完，剩下的这一轮拉不到",
                        platform.label()
                    );
                }
                if more && next {
                    cycle.steps.push_front(Step::List {
                        platform,
                        store,
                        page: page + 1,
                    });
                }
            }
        }
    }

    fn finish_ok(&mut self, now: Instant, now_ms: i64) {
        let State::Running(cycle) = &self.state else {
            return;
        };
        let started_ms = cycle.started_ms;
        let new_bad = cycle.new_bad;
        let mode = cycle.mode;
        let _ = self
            .store
            .set_state("last_success", &started_ms.to_string());
        let _ = self.store.set_state("initialized", "1");
        self.failures = 0;
        self.status.login = Login::In;
        self.status.last_ok = Local.timestamp_millis_opt(now_ms).single();
        self.status.message = if mode == IngestMode::Baseline {
            "首次检查完成（已有评价只入列表，不提醒）".into()
        } else if new_bad > 0 {
            format!("检查完成：发现 {new_bad} 条新差评")
        } else {
            "检查完成：没有新差评".into()
        };
        self.flush(now, now_ms);
        let delay = next_delay(
            self.config.poll.interval_minutes,
            self.config.poll.jitter_percent,
            &mut self.rng,
        );
        self.schedule_next(now, delay);
    }

    fn schedule_next(&mut self, now: Instant, delay: Duration) {
        self.state = State::Idle { next: now + delay };
        self.status.busy = false;
        self.status.next_at = Some(now + delay);
    }

    fn fail(&mut self, now: Instant, now_ms: i64, kind: &str, detail: &str) {
        self.failures += 1;
        tracing::warn!("检查失败 [{kind}] 第 {} 次: {detail}", self.failures);
        self.status.message = format!("检查失败：{detail}");
        if self.failures >= API_ALERT_AFTER {
            let key = format!("apierr:{kind}");
            let last_alert_ms = state_number(self.store.as_ref(), &key).unwrap_or(0);
            if now_ms - last_alert_ms >= API_ALERT_DEDUPE_MS {
                let _ = self.store.set_state(&key, &now_ms.to_string());
                let alert = Alert::system(
                    AlertKind::ApiError,
                    "差评监控：检查连续失败",
                    format!("{detail}。接口可能有变化，请打开程序看看。"),
                );
                self.raise(&alert, now_ms);
            }
        }
        self.schedule_next(
            now,
            backoff(self.failures, self.config.poll.interval_minutes),
        );
    }

    /// 门店 / 列表没给出正常数据（明说没登录的，调用方已经按掉线处理了）：先问一次登录还在不在
    /// （比如会话过期被跳到了一个 HTML 页面），登录还在才按接口出错算。
    fn step_failed(&mut self, now: Instant, now_ms: i64, kind: &str, detail: String) {
        if let State::Running(cycle) = &mut self.state {
            cycle.verify = Some(PendingFailure {
                kind: kind.to_string(),
                detail,
            });
            cycle.steps.clear();
            cycle.steps.push_front(Step::Whoami);
            return;
        }
        self.fail(now, now_ms, kind, &detail);
    }

    fn enter_login_lost(&mut self, now: Instant, now_ms: i64) {
        if matches!(self.state, State::LoginLost { .. }) {
            return;
        }
        let previous_login = self.status.login;
        let every = self.probe_every(now);
        self.state = State::LoginLost {
            next_probe: now + every,
            probe: None,
        };
        self.status.login = Login::Out;
        self.status.busy = false;
        self.status.next_at = None;
        self.status.message = "需要登录：请打开程序登录经营宝（滑块请手动拖）".into();
        self.attention = true;
        // 一次掉线只提醒一次：标记存库里，程序被系统杀掉重启也不会再弹（手机上很常见）
        let notified = self
            .store
            .get_state(LOGIN_LOST_KEY)
            .ok()
            .flatten()
            .is_some_and(|value| !value.is_empty());
        // 从没成功检查过（刚装好、还没登录过）：本来就要登录，不算「登录失效」，不提醒
        let ever_checked = self.store.get_state("initialized").ok().flatten().is_some();
        // 手上根本没有 cookie（升级后第一次、刚退出登录）：也不是掉线
        if previous_login != Login::Out && !notified && ever_checked && !self.credentials.is_empty()
        {
            let _ = self.store.set_state(LOGIN_LOST_KEY, &now_ms.to_string());
            let alert = Alert::system(
                AlertKind::LoginLost,
                "差评监控：需要重新登录",
                "后台登录已失效，监控已暂停。请打开程序登录。",
            );
            self.raise(&alert, now_ms);
        }
    }

    fn login_restored(&mut self, now: Instant, now_ms: i64) {
        self.status.login = Login::In;
        self.attention = false;
        self.settle_login_lost(now_ms);
        // 立刻检查；窗口从上次成功时间开始，补上掉线期间
        self.schedule_next(now, Duration::from_secs(2));
        self.status.message = "已登录，马上检查…".into();
    }

    /// 确认已登录：清掉「已提醒掉线」的标记，下次掉线才会再提醒。
    /// 只有发过「需要重新登录」才发「已恢复」，两条成对出现——包括掉线后程序被杀、重启时已经登录好了的情况。
    fn settle_login_lost(&mut self, now_ms: i64) {
        let marker = self
            .store
            .get_state(LOGIN_LOST_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        if marker.is_empty() {
            return;
        }
        let manual = marker == MANUAL_LOGOUT;
        let _ = self.store.set_state(LOGIN_LOST_KEY, "");
        if !manual && self.store.get_state("initialized").ok().flatten().is_some() {
            let alert = Alert::system(
                AlertKind::LoginRestored,
                "差评监控：已恢复",
                "登录成功，监控已恢复，正在补查掉线期间的评价。",
            );
            self.raise(&alert, now_ms);
        }
    }

    fn flush(&mut self, now: Instant, now_ms: i64) {
        self.last_flush = now;
        // 「出现在列表里的差评都要推」：每轮把当前仍是差评、可提醒的评价补进发件箱，
        // 再统一发。改了阈值、开了渠道都靠这一步补齐，和列表用同一套判断。
        self.collect_delivery(now_ms);
        if self.delivering {
            // 上一批还在路上：等它回来再发，发件箱的同一项不能同时发两次
            self.flush_requested = true;
            return;
        }
        self.flush_requested = false;
        let ids = self.dispatcher.ids();
        if let Err(e) = self.store.enqueue_alertable(&ids, now_ms) {
            tracing::error!("补发件箱出错: {}", diagnostics::error_chain(&e));
        }
        match self.dispatcher.plan(self.store.as_mut(), now_ms) {
            Ok(delivery) if delivery.is_empty() => {}
            Ok(delivery) => {
                self.delivering = true;
                self.runner.submit(delivery);
                // 就地发的 runner 这时已经发完了
                self.collect_delivery(now_ms);
            }
            Err(e) => tracing::error!("推送出错: {}", diagnostics::error_chain(&e)),
        }
    }

    /// runner 发完了就把结果记回发件箱
    fn collect_delivery(&mut self, now_ms: i64) {
        if !self.delivering {
            return;
        }
        let Some(results) = self.runner.collect() else {
            return;
        };
        self.delivering = false;
        for (id, health) in results.channel_health() {
            match health {
                ChannelHealth::Misconfigured(reason) => {
                    self.channel_problems.insert(id, reason);
                }
                ChannelHealth::Working => {
                    self.channel_problems.remove(id);
                }
            }
        }
        if let Err(e) = results.apply(self.store.as_mut(), now_ms) {
            tracing::error!("记推送结果出错: {}", diagnostics::error_chain(&e));
        }
        self.gave_up = self.store.gave_up_count().unwrap_or(self.gave_up);
    }

    /// 系统消息给每个渠道入队，这一拍就发
    fn raise(&mut self, alert: &Alert, now_ms: i64) {
        self.dispatcher
            .enqueue_system(self.store.as_mut(), alert, now_ms);
        self.flush_requested = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::{
        CookieUpdate, InMemoryReviewSource, InMemoryReviewStore, InMemorySecretStore, ReviewFilter,
        SecretStore, SourceError, SubmittedRequest, UnexpectedReason,
    };
    use crate::notify::{Delivery, DeliveryResults, Notifier, NotifyError};
    use crate::reviews::{Review, ReviewKey};
    use std::collections::BTreeMap;

    fn cookies(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }
    use std::sync::{Arc, Mutex};

    /// 把收到的提醒记下来
    struct Recorder(Arc<Mutex<Vec<Alert>>>);
    impl Notifier for Recorder {
        fn id(&self) -> &'static str {
            "toast"
        }
        fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
            self.0.lock().unwrap().push(alert.clone());
            Ok(())
        }
    }

    const COOKIE: &str = "com.sankuai.meishi.fe.kdb-bsid=abc; _lxsdk=1";
    const COOKIE2: &str = "com.sankuai.meishi.fe.kdb-bsid=other; _lxsdk=1";
    const START_MS: i64 = 1_794_400_000_000;
    const HOUR_MS: i64 = 3_600_000;

    fn store_id(id: &str) -> StoreId {
        StoreId::from(id.to_string())
    }

    fn review(platform: Platform, feedback_id: i64, star: f32, add_ms: i64) -> Review {
        let key = ReviewKey {
            platform,
            feedback_id,
        };
        Review {
            key: key.to_string(),
            platform,
            feedback_id,
            add_time: Local.timestamp_millis_opt(add_ms).single().unwrap(),
            star,
            content: "测试".into(),
            replied: false,
            source: String::new(),
            poi_name: String::new(),
            user_name: String::new(),
        }
    }

    /// 美团 7 条、点评 2 条，发布于 now_ms 前 1~7 小时。默认阈值 3.5★：美团 3 条、点评 1 条是差评
    fn seed(source: &InMemoryReviewSource, now_ms: i64) {
        let meituan = [1.0, 0.5, 3.0, 5.0, 4.0, 4.5, 5.0];
        let dianping = [2.5, 4.0];
        let mut reviews = Vec::new();
        let meituan_by_age = (1..).zip(meituan);
        for (hours, star) in meituan_by_age {
            reviews.push(review(
                Platform::Meituan,
                hours,
                star,
                now_ms - hours * HOUR_MS,
            ));
        }
        let dianping_by_age = (1..).zip(dianping);
        for (hours, star) in dianping_by_age {
            reviews.push(review(
                Platform::Dianping,
                100 + hours,
                star,
                now_ms - hours * HOUR_MS,
            ));
        }
        source.add_reviews(reviews);
    }

    /// 接口回了看不懂的东西
    fn odd_reply() -> SourceError {
        SourceError::Unexpected {
            reason: UnexpectedReason::Shape,
            detail: "评价接口：x".into(),
        }
    }

    fn is_list(request: &SourceRequest, platform: Platform, page: u32) -> bool {
        matches!(
            request,
            SourceRequest::ListReviews { platform: listed, page: listed_page, .. }
                if *listed == platform && *listed_page == page
        )
    }

    /// 测试用的宿主：假时钟 + 内存来源 + 内存库
    struct Harness {
        poller: Poller,
        source: InMemoryReviewSource,
        store: InMemoryReviewStore,
        secrets: InMemorySecretStore,
        now: Instant,
        now_ms: i64,
        alerts: Arc<Mutex<Vec<Alert>>>,
    }
    impl Harness {
        /// 来源已登录、有一家门店和种子评价；Poller 手上还没有 cookie
        fn with_store(store: InMemoryReviewStore, alerts: Arc<Mutex<Vec<Alert>>>) -> Harness {
            let now = Instant::now();
            let source = InMemoryReviewSource::default();
            source.log_in();
            source.set_stores(vec![store_id("10000001")]);
            seed(&source, START_MS);
            let secrets = InMemorySecretStore::default();
            Harness {
                poller: open_poller(&store, &secrets, &alerts, now),
                source,
                store,
                secrets,
                now,
                now_ms: START_MS,
                alerts,
            }
        }
        /// 已经登录过（有 cookie）
        fn new() -> Harness {
            let mut harness =
                Harness::with_store(InMemoryReviewStore::default(), Arc::new(Mutex::new(vec![])));
            assert!(harness.poller.set_credentials(COOKIE, "UA/1", harness.now));
            harness
        }
        /// 重启：同一个库、同一个来源，新建 Poller
        fn restart(&self) -> Harness {
            Harness {
                poller: open_poller(&self.store, &self.secrets, &self.alerts, self.now),
                source: self.source.clone(),
                store: self.store.clone(),
                secrets: self.secrets.clone(),
                now: self.now,
                now_ms: self.now_ms,
                alerts: self.alerts.clone(),
            }
        }
        fn advance(&mut self, seconds: u64) {
            self.now += Duration::from_secs(seconds);
            self.now_ms += seconds as i64 * 1000;
            self.poller.pump(&self.source, self.now, self.now_ms);
        }
        /// 跑到这一轮结束（不忙了）
        fn run_cycle(&mut self) {
            for _ in 0..50 {
                self.advance(4);
                if !self.poller.status.busy {
                    return;
                }
            }
            panic!("50 拍内没跑完一轮");
        }
        /// 会话失效：来源不再认这个登录，直到 Poller 发现掉线
        fn lose(&mut self) {
            self.source.log_out();
            for _ in 0..10 {
                if self.poller.status.login == Login::Out {
                    return;
                }
                self.advance(4);
            }
            assert_eq!(self.poller.status.login, Login::Out);
        }
        fn last_request(&self) -> SubmittedRequest {
            self.source.submitted().last().cloned().unwrap()
        }
        fn request_count(&self) -> usize {
            self.source.submitted().len()
        }
        /// 往前走到发出下一个请求（最多 10 拍）
        fn next_request(&mut self) -> SubmittedRequest {
            let count = self.request_count();
            for _ in 0..10 {
                self.advance(4);
                if self.request_count() > count {
                    return self.last_request();
                }
            }
            panic!("10 拍内没有发出新请求");
        }
        fn titles(&self) -> Vec<String> {
            self.alerts
                .lock()
                .unwrap()
                .iter()
                .map(|a| a.title.clone())
                .collect()
        }
    }

    fn open_poller(
        store: &InMemoryReviewStore,
        secrets: &InMemorySecretStore,
        alerts: &Arc<Mutex<Vec<Alert>>>,
        now: Instant,
    ) -> Poller {
        let dispatcher = Dispatcher::new(vec![Box::new(Recorder(alerts.clone()))]);
        Poller::new(
            Config::default(),
            Box::new(store.clone()),
            Box::new(secrets.clone()),
            dispatcher,
            now,
        )
    }

    /// 配置文件直接改了阈值再启动：库里的差评标记按新阈值重算
    #[test]
    fn startup_relabels_with_current_threshold() {
        let mut store = InMemoryReviewStore::default();
        store
            .ingest(
                &[review(Platform::Meituan, 1, 4.0, START_MS)],
                &Config::default().rules(),
                &[],
                IngestMode::Alert,
                START_MS,
            )
            .unwrap();
        assert!(
            store.recent(10, ReviewFilter::BadOnly).unwrap().is_empty(),
            "默认 3.5★ 时 4★ 不是差评"
        );
        let mut config = Config::default();
        config.rules.meituan_max_star = 5.0;
        let _poller = Poller::new(
            config,
            Box::new(store.clone()),
            Box::new(InMemorySecretStore::default()),
            Dispatcher::new(vec![]),
            Instant::now(),
        );
        assert_eq!(
            store.recent(10, ReviewFilter::BadOnly).unwrap().len(),
            1,
            "阈值改成 5★ 后启动，4★ 算差评"
        );
    }

    #[test]
    fn set_config_reschedules_only_when_poll_changes() {
        let alerts = Arc::default();
        let now = Instant::now();
        let mut poller = open_poller(
            &InMemoryReviewStore::default(),
            &InMemorySecretStore::default(),
            &alerts,
            now,
        );
        let next = poller.status.next_at;
        let mut config = Config::default();
        config.notify.enabled = vec![];
        let later = now + Duration::from_secs(60);
        poller.set_config(config.clone(), Dispatcher::new(vec![]), later);
        assert_eq!(poller.status.next_at, next, "频率没变：不往后推");
        assert_eq!(poller.config().notify.enabled, Vec::<String>::new());
        config.poll.interval_minutes = 30;
        poller.set_config(config, Dispatcher::new(vec![]), later);
        assert_ne!(poller.status.next_at, next, "频率变了：按新间隔重排");
    }

    #[test]
    fn requests_carry_credentials() {
        let mut harness = Harness::new();
        harness.advance(4);
        let first = harness.last_request();
        assert_eq!(
            first.request,
            SourceRequest::ListStores,
            "还没门店缓存，先取门店"
        );
        assert_eq!(
            first.credentials.cookies,
            cookies(&[("_lxsdk", "1"), ("com.sankuai.meishi.fe.kdb-bsid", "abc")])
        );
        assert_eq!(first.credentials.user_agent, "UA/1");
        let second = harness.next_request();
        assert!(
            matches!(
                &second.request,
                SourceRequest::ListReviews { platform: Platform::Meituan, store, page: 1, .. }
                    if *store == store_id("10000001")
            ),
            "{:?}",
            second.request
        );
        assert_eq!(second.credentials, first.credentials);
    }

    #[test]
    fn first_cycle_is_baseline_then_new_review_alerts() {
        let mut harness = Harness::new();
        harness.run_cycle();
        assert!(
            harness.titles().is_empty(),
            "首次只做基线：{:?}",
            harness.titles()
        );
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(!harness.poller.status.busy);
        assert_eq!(
            harness
                .store
                .recent(100, ReviewFilter::BadOnly)
                .unwrap()
                .len(),
            4,
            "美团 3 条差评 + 点评 1 条（2.5）"
        );
        assert!(
            harness
                .source
                .submitted()
                .iter()
                .all(|sent| sent.request != SourceRequest::CheckLogin),
            "正常一轮不问登录"
        );

        // 第二轮：点评多了一条 1 星
        let fresh = review(Platform::Dianping, 99, 1.0, harness.now_ms - 60_000);
        harness.source.add_reviews(vec![fresh]);
        harness.advance(13 * 60);
        harness.run_cycle();
        assert_eq!(harness.titles(), vec!["点评 1★ 新差评".to_string()]);
        // 第三轮重复数据不再提醒
        harness.advance(13 * 60);
        harness.run_cycle();
        assert_eq!(harness.titles().len(), 1);
    }

    #[test]
    fn list_request_uses_window_and_poi() {
        let mut harness = Harness::new();
        harness.advance(4);
        let list = harness.next_request();
        let SourceRequest::ListReviews { store, window, .. } = list.request else {
            panic!("取完门店就查列表：{:?}", list.request);
        };
        assert_eq!(store, store_id("10000001"));
        assert_eq!(
            window.end_ms - window.start_ms,
            48 * 3_600_000,
            "首次回看 48 小时"
        );
    }

    #[test]
    fn paginates_by_total() {
        let mut harness = Harness::new();
        // 美团一共 45 条（种子 7 条 + 38 条）→ 需要 3 页
        let more: Vec<Review> = (0..38)
            .map(|i| {
                review(
                    Platform::Meituan,
                    1000 + i,
                    5.0,
                    START_MS - 8 * HOUR_MS - i * 60_000,
                )
            })
            .collect();
        harness.source.add_reviews(more);
        harness.advance(4);
        assert_eq!(harness.last_request().request, SourceRequest::ListStores);
        let mut requests = Vec::new();
        for _ in 0..4 {
            requests.push(harness.next_request().request);
        }
        assert!(is_list(&requests[0], Platform::Meituan, 1), "{requests:?}");
        assert!(is_list(&requests[1], Platform::Meituan, 2), "{requests:?}");
        assert!(is_list(&requests[2], Platform::Meituan, 3), "{requests:?}");
        assert!(is_list(&requests[3], Platform::Dianping, 1), "{requests:?}");
    }

    /// 两次检查之间新评价超过翻页上限（每平台 max_pages × 20 条）：最旧的那些不能丢
    #[test]
    fn burst_beyond_page_limit_is_not_lost() {
        let mut harness = Harness::new();
        harness.run_cycle();
        let burst: Vec<Review> = (0..130)
            .map(|i| {
                review(
                    Platform::Meituan,
                    5000 + i,
                    1.0,
                    harness.now_ms - 60_000 - i * 1000,
                )
            })
            .collect();
        harness.source.add_reviews(burst);
        for _ in 0..3 {
            harness.advance(13 * 60);
            harness.run_cycle();
        }
        let stored = harness.store.recent(10_000, ReviewFilter::All).unwrap();
        let seen = stored
            .iter()
            .filter(|stored| (5000..5130).contains(&stored.review.feedback_id))
            .count();
        assert_eq!(seen, 130, "一轮拉不完的，后面几轮要补上");
    }

    /// 配置对不对由测试控制的渠道
    struct Switchable(Arc<Mutex<bool>>);
    impl Notifier for Switchable {
        fn id(&self) -> &'static str {
            "toast"
        }
        fn send(&self, _alert: &Alert) -> Result<(), NotifyError> {
            if *self.0.lock().unwrap() {
                Err(NotifyError::Misconfigured {
                    reason: "appsecret 不对".into(),
                })
            } else {
                Ok(())
            }
        }
    }

    /// 配置不对：一直提示、不记次数；修好后发出去一条提示就消失，积压的补发
    #[test]
    fn misconfigured_channel_is_reported_until_it_works() {
        let mut harness = Harness::new();
        harness.run_cycle();
        let broken = Arc::new(Mutex::new(true));
        let dispatcher = Dispatcher::new(vec![Box::new(Switchable(broken.clone()))]);
        let now = harness.now;
        harness
            .poller
            .set_config(Config::default(), dispatcher, now);
        let fresh = review(Platform::Dianping, 99, 1.0, harness.now_ms - 60_000);
        harness.source.add_reviews(vec![fresh]);
        harness.advance(13 * 60);
        harness.run_cycle();
        let problems: Vec<(&str, &str)> = harness.poller.channel_problems().collect();
        assert_eq!(problems, [("toast", "appsecret 不对")]);
        let attempts: Vec<u32> = harness
            .store
            .due_outbox(i64::MAX)
            .unwrap()
            .iter()
            .map(|item| item.attempts)
            .collect();
        assert_eq!(attempts, [0], "不记次数");
        *broken.lock().unwrap() = false;
        harness.advance(61);
        assert!(
            harness.poller.channel_problems().next().is_none(),
            "修好后发出去一条，提示消失"
        );
        assert!(
            harness.store.due_outbox(i64::MAX).unwrap().is_empty(),
            "积压的补发了"
        );
    }

    /// 发送交给别的线程、由测试决定什么时候发完的 runner
    #[derive(Clone, Default)]
    struct ManualRunner(Arc<Mutex<ManualState>>);

    #[derive(Default)]
    struct ManualState {
        waiting: Option<Delivery>,
        done: Option<DeliveryResults>,
        submitted: u32,
    }

    impl ManualRunner {
        /// 把交来的那批发出去（结果等 Poller 下一拍来取）
        fn finish(&self) {
            let mut state = self.0.lock().unwrap();
            if let Some(delivery) = state.waiting.take() {
                state.done = Some(delivery.run());
            }
        }

        fn submitted(&self) -> u32 {
            self.0.lock().unwrap().submitted
        }
    }

    impl DeliveryRunner for ManualRunner {
        fn submit(&mut self, delivery: Delivery) {
            let mut state = self.0.lock().unwrap();
            state.submitted += 1;
            state.waiting = Some(delivery);
        }

        fn collect(&mut self) -> Option<DeliveryResults> {
            self.0.lock().unwrap().done.take()
        }
    }

    /// 发送在别的线程上：交出去以后轮询照常，上一批没回来不交新的，结果回来才记成已发
    #[test]
    fn background_delivery_is_recorded_when_it_comes_back() {
        let mut harness = Harness::new();
        harness.run_cycle();
        let runner = ManualRunner::default();
        harness.poller.set_delivery_runner(Box::new(runner.clone()));
        let fresh = review(Platform::Dianping, 99, 1.0, harness.now_ms - 60_000);
        harness.source.add_reviews(vec![fresh]);
        harness.advance(13 * 60);
        harness.run_cycle();
        assert_eq!(runner.submitted(), 1, "这一轮的新差评交出去了");
        assert!(harness.titles().is_empty(), "还没发");
        harness.advance(70);
        harness.advance(70);
        assert_eq!(runner.submitted(), 1, "上一批没回来，不再交");
        runner.finish();
        assert_eq!(harness.titles(), vec!["点评 1★ 新差评".to_string()]);
        assert_eq!(
            harness.store.due_outbox(i64::MAX).unwrap().len(),
            1,
            "结果交回来之前发件箱里还是待发"
        );
        harness.advance(1);
        assert!(
            harness.store.due_outbox(i64::MAX).unwrap().is_empty(),
            "下一拍取回结果，记成已发"
        );
        assert_eq!(runner.submitted(), 1, "没有剩下要发的，不再交");
    }

    #[test]
    fn without_credentials_waits_silently_then_starts() {
        // 新装 / 升级后第一次：没有 cookie → 直接等登录，不发请求、不提醒（哪怕以前成功检查过）
        let mut harness =
            Harness::with_store(InMemoryReviewStore::default(), Arc::new(Mutex::new(vec![])));
        let _ = harness.store.set_state("initialized", "1");
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(harness.poller.attention);
        harness.advance(30 * 60);
        assert_eq!(harness.request_count(), 0, "没有 cookie 不敲接口");
        assert!(harness.titles().is_empty());
        // 宿主从登录网页取到 cookie → 马上探测 → 恢复 → 开始检查
        assert!(
            !harness.poller.set_credentials("  ", "UA", harness.now),
            "空的不收"
        );
        assert!(harness.poller.set_credentials(COOKIE, "UA/2", harness.now));
        harness.advance(1);
        let probe = harness.last_request();
        assert_eq!(probe.request, SourceRequest::CheckLogin);
        assert_eq!(probe.credentials.user_agent, "UA/2");
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(harness.titles().is_empty(), "不是掉线恢复，不发「已恢复」");
        assert_eq!(
            harness.next_request().request,
            SourceRequest::ListStores,
            "开始新一轮（还没门店缓存，先取门店）"
        );
        assert!(harness.poller.status.busy);
    }

    #[test]
    fn list_login_lost_pauses_alerts_once_then_restores() {
        let mut harness = Harness::new();
        harness.run_cycle();
        harness.source.log_out(); // 会话失效：列表接口直接说没登录
        harness.advance(13 * 60);
        assert!(
            is_list(&harness.last_request().request, Platform::Meituan, 1),
            "有门店缓存：一上来就查列表"
        );
        let count = harness.request_count();
        harness.advance(4);
        assert_eq!(harness.request_count(), count, "明说没登录就不用再问登录");
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(harness.poller.attention);
        assert_eq!(harness.titles(), vec!["差评监控：需要重新登录".to_string()]);
        // 掉线期间只探测登录，而且慢慢来
        let count = harness.request_count();
        for _ in 0..60 {
            harness.advance(60);
        }
        let probes = harness.source.submitted()[count..].to_vec();
        assert!(
            probes
                .iter()
                .all(|sent| sent.request == SourceRequest::CheckLogin)
        );
        assert!(
            (10..=13).contains(&probes.len()),
            "一小时约 12 次（5 分钟一次）：{}",
            probes.len()
        );
        // 用户重新登录，宿主交来新 cookie → 马上探测 → 恢复并立即检查
        harness.source.log_in();
        harness
            .poller
            .set_credentials("com.sankuai.meishi.fe.kdb-bsid=new", "", harness.now);
        harness.advance(1);
        let probe = harness.last_request();
        assert_eq!(probe.request, SourceRequest::CheckLogin);
        assert_eq!(
            probe.credentials.cookies,
            cookies(&[("com.sankuai.meishi.fe.kdb-bsid", "new")])
        );
        assert_eq!(probe.credentials.user_agent, "UA/1", "没给新 UA 就沿用旧的");
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(harness.titles().contains(&"差评监控：已恢复".to_string()));
        harness.advance(3);
        assert_eq!(
            harness.last_request().request,
            SourceRequest::ListStores,
            "恢复后马上开始新一轮（会话变了，先重新取门店）"
        );
        assert!(harness.poller.status.busy);
    }

    #[test]
    fn odd_list_error_asks_whoami_before_blaming_api() {
        let mut harness = Harness::new();
        harness.run_cycle();
        // 接口回了个看不懂的东西：先问登录；登录还在 → 算接口出错，不算掉线
        harness.source.fail_next(odd_reply());
        harness.advance(13 * 60);
        assert_eq!(harness.next_request().request, SourceRequest::CheckLogin);
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(!harness.poller.status.busy, "这一轮作废，等退避后重试");
        assert!(harness.poller.status.message.contains("接口"));
        // 会话过期：列表又回了看不懂的东西，这次登录也确实没了 → 掉线
        harness.source.fail_next(odd_reply());
        harness.poller.check_now(harness.now);
        harness.lose();
        assert_eq!(
            harness.last_request().request,
            SourceRequest::CheckLogin,
            "问过登录才判掉线"
        );
        assert_eq!(harness.titles(), vec!["差评监控：需要重新登录".to_string()]);
    }

    #[test]
    fn failed_probe_retries_fast_after_new_cookie() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.lose();
        harness
            .poller
            .set_credentials("bsid=half-way", "", harness.now);
        harness.advance(1);
        assert_eq!(harness.last_request().request, SourceRequest::CheckLogin);
        harness.advance(4); // 登录跳转还没走完，cookie 暂时无效
        let count = harness.request_count();
        harness.advance(16);
        assert_eq!(
            harness.request_count(),
            count + 1,
            "刚交来 cookie 的几分钟里 15 秒重试一次"
        );
    }

    #[test]
    fn login_lost_alert_survives_restart() {
        // 掉线 → 进程被杀 → 重启后 cookie 仍失效：不再重复提醒
        // restart 用同一个库的克隆新建 Poller，相当于重启后重新打开
        let alerts = Arc::new(Mutex::new(vec![]));
        let mut harness = Harness::with_store(InMemoryReviewStore::default(), alerts.clone());
        let _ = harness.store.set_state("initialized", "1");
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.advance(4);
        harness.lose();
        assert_eq!(alerts.lock().unwrap().len(), 1);
        for _ in 0..3 {
            harness = harness.restart();
            assert!(
                harness.poller.has_credentials(),
                "cookie 存在库里，重启后还在"
            );
            harness.advance(4);
            harness.lose();
        }
        assert_eq!(alerts.lock().unwrap().len(), 1, "重启 3 次只提醒过 1 次");

        // 再重启时已经登录好了 → 发「已恢复」并清标记；之后再掉线要重新提醒
        harness = harness.restart();
        harness.source.log_in();
        harness.run_cycle();
        assert_eq!(harness.poller.status.login, Login::In);
        harness.advance(13 * 60);
        harness.lose();
        let titles: Vec<String> = harness
            .titles()
            .into_iter()
            .filter(|t| t.starts_with("差评监控"))
            .collect();
        assert_eq!(
            titles,
            [
                "差评监控：需要重新登录",
                "差评监控：已恢复",
                "差评监控：需要重新登录"
            ]
        );
    }

    #[test]
    fn manual_logout_is_silent_and_rearms() {
        // 主动退出：丢掉 cookie、不提醒，重启后也不提醒；重新登录不弹「已恢复」；之后真掉线照常提醒
        // restart 用同一个库的克隆新建 Poller，相当于重启后重新打开
        let alerts = Arc::new(Mutex::new(vec![]));
        let mut harness = Harness::with_store(InMemoryReviewStore::default(), alerts.clone());
        let _ = harness.store.set_state("initialized", "1");
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.poller.logout(harness.now, 0);
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(!harness.poller.has_credentials());
        harness.advance(30 * 60);
        assert_eq!(harness.request_count(), 0);
        harness = harness.restart();
        assert!(
            !harness.poller.has_credentials(),
            "退出后库里的 cookie 也清掉了"
        );
        assert!(
            matches!(harness.secrets.load_credentials(), Ok(None)),
            "密钥保管里也清掉了"
        );
        harness.advance(4);
        assert!(
            alerts.lock().unwrap().is_empty(),
            "主动退出不提醒，重启后也不提醒"
        );

        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.advance(1);
        assert_eq!(harness.last_request().request, SourceRequest::CheckLogin);
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(alerts.lock().unwrap().is_empty(), "重新登录不发「已恢复」");

        harness.lose();
        assert_eq!(harness.titles(), ["差评监控：需要重新登录"]);
    }

    #[test]
    fn new_session_refetches_pois() {
        // 换账号（会话变了）：缓存的门店可能是上一个账号的，要重新取
        let mut harness = Harness::new();
        harness.run_cycle();
        harness.poller.logout(harness.now, harness.now_ms);
        harness.source.set_stores(vec![store_id("20000002")]);
        harness.poller.set_credentials(COOKIE2, "UA", harness.now);
        harness.advance(1);
        assert_eq!(harness.last_request().request, SourceRequest::CheckLogin);
        harness.advance(4);
        assert_eq!(harness.next_request().request, SourceRequest::ListStores);
        let list = harness.next_request();
        assert!(
            matches!(&list.request, SourceRequest::ListReviews { store, .. } if *store == store_id("20000002")),
            "{:?}",
            list.request
        );
    }

    #[test]
    fn same_session_keeps_cached_pois() {
        // 会话没变、只是埋点 cookie 变了：门店缓存照用
        let mut harness = Harness::new();
        harness.run_cycle();
        harness.poller.set_credentials(
            "com.sankuai.meishi.fe.kdb-bsid=abc; _lxsdk=2",
            "UA/1",
            harness.now,
        );
        harness.poller.check_now(harness.now);
        harness.advance(1);
        assert!(is_list(
            &harness.last_request().request,
            Platform::Meituan,
            1
        ));
    }

    #[test]
    fn new_session_while_running_drops_old_replies() {
        // 正在用旧账号取门店时换了账号：旧账号的回音不能写进缓存，马上用新账号重来
        let mut harness = Harness::new();
        harness.advance(4);
        assert_eq!(harness.last_request().request, SourceRequest::ListStores);
        harness.poller.set_credentials(COOKIE2, "UA", harness.now);
        harness.advance(1); // 旧账号的门店回音这时才到
        assert!(harness.poller.cached_store_ids().is_empty());
        let retry = harness.last_request();
        assert_eq!(retry.request, SourceRequest::ListStores);
        assert_eq!(retry.credentials.session(), "other");
    }

    #[test]
    fn logout_while_running_drops_pending_reply() {
        let mut harness = Harness::new();
        harness.advance(4);
        let pending = harness.last_request().id;
        harness.poller.logout(harness.now, 0);
        // 退出前发出的请求晚到了（哪怕说已登录）：不应把状态改回已登录
        let late = SourceReply {
            id: pending,
            outcome: Ok(SourceData::LoggedIn),
            cookie_updates: Vec::new(),
        };
        harness.poller.on_reply(&late, harness.now, harness.now_ms);
        harness.advance(1);
        assert_eq!(harness.poller.status.login, Login::Out);
    }

    #[test]
    fn set_cookie_in_replies_is_kept() {
        let mut harness =
            Harness::with_store(InMemoryReviewStore::default(), Arc::new(Mutex::new(vec![])));
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        let set = |name: &str, value: &str| CookieUpdate::Set {
            name: name.into(),
            value: value.into(),
        };
        harness
            .source
            .renew_cookies(vec![set("_lxsdk", "2"), set("fresh", "1")]);
        harness.advance(4);
        let list = harness.next_request();
        assert_eq!(
            list.credentials.cookies,
            cookies(&[
                ("_lxsdk", "2"),
                ("com.sankuai.meishi.fe.kdb-bsid", "abc"),
                ("fresh", "1")
            ])
        );
        let harness = harness.restart();
        assert!(
            harness.poller.credentials().cookies.get("fresh") == Some(&"1".to_string()),
            "续发的 cookie 存进了库"
        );
        assert!(
            harness
                .secrets
                .load_credentials()
                .unwrap()
                .unwrap()
                .cookies
                .get("fresh")
                == Some(&"1".to_string()),
            "交给了密钥保管（存成什么样由适配器的测试管）"
        );
    }

    #[test]
    fn timeouts_back_off_and_alert_after_three() {
        let mut harness = Harness::new();
        harness.source.go_silent();
        harness.advance(4);
        for i in 0..3 {
            assert_eq!(harness.last_request().request, SourceRequest::ListStores);
            harness.advance(25); // 超时
            assert!(!harness.poller.status.busy, "第 {i} 次超时后回到空闲");
            harness.poller.check_now(harness.now);
            harness.advance(1);
        }
        assert_eq!(harness.titles(), vec!["差评监控：检查连续失败".to_string()]);
        // 6 小时内同类错误不重复提醒
        for _ in 0..3 {
            harness.advance(25);
            harness.poller.check_now(harness.now);
            harness.advance(1);
        }
        assert_eq!(harness.titles().len(), 1);
    }

    #[test]
    fn network_error_is_failure_not_logout() {
        let mut harness = Harness::new();
        harness.source.fail_next(SourceError::Network);
        harness.advance(4);
        harness.advance(1);
        assert!(harness.poller.status.message.contains("网络"));
        assert_ne!(harness.poller.status.login, Login::Out, "断网不等于掉线");
        assert!(!harness.poller.status.busy);
    }

    #[test]
    fn bad_shape_counts_as_failure() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.source.fail_next(odd_reply());
        harness.run_cycle(); // 列表看不懂 → 问登录（还在）→ 算接口出错
        assert!(harness.poller.status.message.contains("接口"));
        assert!(!harness.poller.status.busy);
        // 明说没登录（303 / 401）：直接算掉线，不再问登录
        harness.poller.check_now(harness.now);
        harness.source.fail_next(SourceError::LoginLost);
        harness.advance(1);
        let count = harness.request_count();
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::Out);
        assert_eq!(harness.request_count(), count);
    }

    #[test]
    fn stale_reply_ignored() {
        let mut harness = Harness::new();
        harness.advance(4);
        let stale = SourceReply {
            id: RequestId(999),
            outcome: Ok(SourceData::LoggedIn),
            cookie_updates: Vec::new(),
        };
        harness.poller.on_reply(&stale, harness.now, harness.now_ms);
        assert!(harness.poller.status.busy, "不认识的请求编号不影响当前轮");
    }
}
