//! 轮询状态机：(门店列表) → 各平台评价列表（翻页）→ 入库 → 推送。正常一轮只有这几个请求。
//!
//! 请求由这里拼好（带上登录 cookie），经 [`Transport`] 直接发给经营宝接口，结果由宿主喂给 `on_reply`。
//! 不碰网页：网页只用来登录，登录完宿主把 cookie 交给 [`Poller::set_credentials`]，之后就可以关掉网页。
//! 掉线判断：列表 / 门店接口明说没登录（401、303）就是掉线；回了别的怪东西，再带着 cookie 问一次
//! whoami（「我是谁」），答不上来才算登录失效。掉线后只用 whoami 慢慢探测，等用户重新登录。
use crate::call::Call;
use crate::config::Config;
use crate::credentials::Credentials;
use crate::http_reply::{HttpFailure, HttpReply};
use crate::list_page::ListPage;
use crate::login::Login;
use crate::notify::{Alert, AlertKind, Dispatcher};
use crate::platform::Platform;
use crate::schedule::{backoff, next_delay};
use crate::store::{IngestMode, Store};
use crate::time_range::TimeRange;
use crate::transport::Transport;
use chrono::{DateTime, Local, TimeZone};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::Value;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const PAGE_SIZE: u32 = 20;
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
const CREDENTIALS_KEY: &str = "credentials";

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
        poi: String,
        page: u32,
    },
}

struct Waiting {
    request_id: String,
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
        probe: Option<String>,
    },
}

pub struct Poller {
    config: Config,
    pub store: Store,
    dispatcher: Dispatcher,
    rng: StdRng,
    state: State,
    failures: u32,
    /// 请求编号的计数器
    request_counter: u64,
    last_flush: Instant,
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
fn state_number(store: &Store, key: &str) -> Option<i64> {
    let text = store.get_state(key).ok().flatten()?;
    text.parse().ok()
}

impl Poller {
    pub fn new(config: Config, store: Store, dispatcher: Dispatcher, now: Instant) -> Self {
        let last_ok = state_number(&store, "last_success")
            .and_then(|ms| Local.timestamp_millis_opt(ms).single());
        let credentials = store
            .get_state(CREDENTIALS_KEY)
            .ok()
            .flatten()
            .filter(|sealed| !sealed.is_empty())
            .and_then(|sealed| Credentials::unseal(&sealed))
            .unwrap_or_default();
        Self {
            config,
            store,
            dispatcher,
            rng: StdRng::from_os_rng(),
            state: State::Idle {
                next: now + FIRST_CHECK_DELAY,
            },
            failures: 0,
            request_counter: 0,
            last_flush: now,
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

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn has_credentials(&self) -> bool {
        !self.credentials.is_empty()
    }

    /// 当前的登录 cookie（评价页自己发查询时拿一份去用）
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
                self.forget_pois(now);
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
    fn forget_pois(&mut self, now: Instant) {
        if let Err(e) = self.store.set_state("pois", "") {
            tracing::error!("清门店缓存失败: {e:#}");
        }
        if matches!(self.state, State::Running(_)) {
            self.schedule_next(now, Duration::ZERO);
        }
    }

    fn save_credentials(&self) {
        let sealed = if self.credentials.is_empty() {
            String::new()
        } else {
            self.credentials.seal()
        };
        if let Err(e) = self.store.set_state(CREDENTIALS_KEY, &sealed) {
            tracing::error!("保存登录 cookie 失败: {e:#}");
        }
    }

    /// 应用新配置（已校验）。阈值变化会重新标记列表；下一轮按新间隔排期。
    pub fn set_config(&mut self, config: Config, dispatcher: Dispatcher, now: Instant) {
        if config.rules() != self.config.rules() {
            if let Err(e) = self.store.reclassify(&config.rules()) {
                tracing::warn!("重新标记失败: {e:#}");
            }
            self.list_dirty = true;
        }
        self.config = config;
        self.dispatcher = dispatcher;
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

    fn next_request_id(&mut self) -> String {
        self.request_counter += 1;
        format!("r{}", self.request_counter)
    }

    fn probe_every(&self, now: Instant) -> Duration {
        match self.credentials_at {
            Some(at) if now.saturating_duration_since(at) < LOGIN_FAST_WINDOW => LOGIN_PROBE_FAST,
            _ => LOGIN_PROBE_SLOW,
        }
    }

    pub fn tick(&mut self, transport: &dyn Transport, now: Instant, now_ms: i64) {
        if now.duration_since(self.last_flush) >= FLUSH_EVERY {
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
                            *probe = Some(request_id.clone());
                            *next_probe = now + every;
                        }
                        transport
                            .send(&request_id, Call::Whoami.to_http(&self.credentials, now_ms));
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
            let call = self.call_for(&step);
            if let State::Running(cycle) = &mut self.state {
                cycle.waiting = Some(Waiting {
                    request_id: request_id.clone(),
                    step,
                    deadline: now + REPLY_TIMEOUT,
                });
            }
            transport.send(&request_id, call.to_http(&self.credentials, now_ms));
        } else if let State::Running(cycle) = &self.state
            && cycle.waiting.is_none()
            && cycle.steps.is_empty()
            && now >= cycle.gap_until
        {
            self.finish_ok(now, now_ms);
        }
    }

    fn call_for(&self, step: &Step) -> Call {
        match step {
            Step::Whoami => Call::Whoami,
            Step::Pois => Call::Pois,
            Step::List {
                platform,
                poi,
                page,
            } => {
                let window = match &self.state {
                    State::Running(cycle) => cycle.window,
                    State::Idle { .. } | State::LoginLost { .. } => TimeRange {
                        start_ms: 0,
                        end_ms: 0,
                    },
                };
                let body = serde_json::json!({
                    "pageNo": page, "pageSize": PAGE_SIZE, "poiId": poi,
                    "startTime": window.start_ms, "endTime": window.end_ms,
                    "replyType": "全部", "starType": "全部", "sourceType": "全部", "userType": "全部",
                    "timeType": "全部",
                });
                Call::List {
                    platform: *platform,
                    body: body.to_string(),
                }
            }
        }
    }

    /// 上一次取到的门店（评价页查询用第一家）
    pub fn cached_pois(&self) -> Vec<String> {
        let cached: Option<Vec<String>> = self
            .store
            .get_state("pois")
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok());
        cached.unwrap_or_default()
    }

    fn list_steps(&self, pois: &[String]) -> Vec<Step> {
        let mut steps = Vec::new();
        for platform in Platform::ALL {
            if !self.config.rules.platforms.contains(&platform) {
                continue;
            }
            for poi in pois {
                steps.push(Step::List {
                    platform,
                    poi: poi.clone(),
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
            state_number(&self.store, "last_success"),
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
        let pois = self.cached_pois();
        if pois.is_empty() {
            steps.push_back(Step::Pois);
        } else {
            steps.extend(self.list_steps(&pois));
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

    pub fn on_reply(&mut self, reply: &HttpReply, now: Instant, now_ms: i64) {
        // 和浏览器一样：接口续发的 cookie 记下来
        if !reply.set_cookie.is_empty() && !self.credentials.is_empty() {
            let mut changed = false;
            for line in &reply.set_cookie {
                changed |= self.credentials.apply_set_cookie(line, now_ms);
            }
            if changed {
                self.save_credentials();
            }
        }
        // 掉线状态下的探测回音
        if let State::LoginLost { probe, .. } = &mut self.state {
            if probe.as_deref() == Some(reply.request_id.as_str()) {
                *probe = None;
                if whoami_ok(reply) {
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
        if reply.request_id != waiting.request_id {
            return;
        }
        let step = waiting.step.clone();
        cycle.waiting = None;
        cycle.gap_until = now + Duration::from_millis(self.rng.random_range(1000..=3000));

        if let Some(failure) = reply.error {
            let what = match failure {
                HttpFailure::Timeout => "接口没有响应（超时）",
                HttpFailure::Network => "连不上经营宝（网络错误）",
            };
            self.fail(now, now_ms, failure.as_str(), what);
            return;
        }
        let status = reply.status.unwrap_or(0);
        let body = reply.body.as_str();
        match step {
            Step::Whoami => {
                if !whoami_ok(reply) {
                    self.enter_login_lost(now, now_ms);
                    return;
                }
                self.status.login = Login::In;
                self.settle_login_lost();
                // 登录还在：刚才那个错就是接口本身的问题
                let pending = match &mut self.state {
                    State::Running(cycle) => cycle.verify.take(),
                    State::Idle { .. } | State::LoginLost { .. } => None,
                };
                if let Some(pending) = pending {
                    self.fail(now, now_ms, &pending.kind, &pending.detail);
                }
            }
            Step::Pois => {
                let pois = extract_pois(body);
                if status != 200 || pois.is_empty() {
                    self.step_failed(now, now_ms, reply, "pois", "没取到门店列表".into());
                    return;
                }
                let _ = self
                    .store
                    .set_state("pois", &serde_json::to_string(&pois).unwrap_or_default());
                let steps = self.list_steps(&pois);
                if let State::Running(cycle) = &mut self.state {
                    cycle.steps.extend(steps);
                }
            }
            Step::List {
                platform,
                poi,
                page,
            } => {
                if status != 200 {
                    self.step_failed(
                        now,
                        now_ms,
                        reply,
                        "http",
                        format!("{} 评价接口返回 HTTP {status}", platform.label()),
                    );
                    return;
                }
                let parsed = match ListPage::from_json(platform, body) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        self.step_failed(
                            now,
                            now_ms,
                            reply,
                            "shape",
                            format!("{} 评价接口：{e}", platform.label()),
                        );
                        return;
                    }
                };
                // 拿到了正常数据，登录当然还在（掉线后恢复的「已恢复」也在这里补发）
                self.status.login = Login::In;
                self.settle_login_lost();
                let rules = self.config.rules();
                let ids = self.dispatcher.ids();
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
                    Err(e) => tracing::error!("入库失败: {e:#}"),
                }
                self.list_dirty = true;
                if page * PAGE_SIZE < parsed.total
                    && page < self.config.poll.max_pages
                    && !parsed.reviews.is_empty()
                {
                    cycle.steps.push_front(Step::List {
                        platform,
                        poi,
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
            let last_alert_ms = state_number(&self.store, &key).unwrap_or(0);
            if now_ms - last_alert_ms >= API_ALERT_DEDUPE_MS {
                let _ = self.store.set_state(&key, &now_ms.to_string());
                self.dispatcher.system(&Alert::system(
                    AlertKind::ApiError,
                    "差评监控：检查连续失败",
                    format!("{detail}。接口可能有变化，请打开程序看看。"),
                ));
            }
        }
        self.schedule_next(
            now,
            backoff(self.failures, self.config.poll.interval_minutes),
        );
    }

    /// 门店 / 列表接口没给出正常数据。明说没登录（401、303）就是掉线；
    /// 别的错（比如会话过期被跳到一个 HTML 页面）先问一次 whoami，登录还在才按接口出错算。
    fn step_failed(
        &mut self,
        now: Instant,
        now_ms: i64,
        reply: &HttpReply,
        kind: &str,
        detail: String,
    ) {
        if reply.is_login_lost() {
            self.enter_login_lost(now, now_ms);
            return;
        }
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
            self.dispatcher.system(&Alert::system(
                AlertKind::LoginLost,
                "差评监控：需要重新登录",
                "后台登录已失效，监控已暂停。请打开程序登录。",
            ));
        }
    }

    fn login_restored(&mut self, now: Instant, _now_ms: i64) {
        self.status.login = Login::In;
        self.attention = false;
        self.settle_login_lost();
        // 立刻检查；窗口从上次成功时间开始，补上掉线期间
        self.schedule_next(now, Duration::from_secs(2));
        self.status.message = "已登录，马上检查…".into();
    }

    /// 确认已登录：清掉「已提醒掉线」的标记，下次掉线才会再提醒。
    /// 只有发过「需要重新登录」才发「已恢复」，两条成对出现——包括掉线后程序被杀、重启时已经登录好了的情况。
    fn settle_login_lost(&mut self) {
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
            self.dispatcher.system(&Alert::system(
                AlertKind::LoginRestored,
                "差评监控：已恢复",
                "登录成功，监控已恢复，正在补查掉线期间的评价。",
            ));
        }
    }

    fn flush(&mut self, now: Instant, now_ms: i64) {
        self.last_flush = now;
        if let Err(e) = self.dispatcher.flush(&mut self.store, now_ms) {
            tracing::error!("推送出错: {e:#}");
        }
    }
}

/// getUserInfo 是否表示已登录。实测已登录时返回
/// `{"user":{"id":100000001,"login":"demo_sub",...}}`；兼容 `data` 包一层的格式。
/// 登录失效时接口会跳转到登录页（拿到的是 HTML）或返回错误码，都判为没登录。
fn whoami_ok(reply: &HttpReply) -> bool {
    if reply.error.is_some() || reply.status != Some(200) {
        return false;
    }
    let Ok(value): Result<Value, _> = serde_json::from_str(&reply.body) else {
        return false;
    };
    let code_bad = ["code", "status"].iter().any(|key| {
        value
            .get(*key)
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0 && code != 200)
    });
    let user = value
        .get("user")
        .or_else(|| value.get("data").and_then(|data| data.get("user")))
        .or_else(|| value.get("data"));
    let has_user = user.is_some_and(|user| {
        user.is_object()
            && ["login", "id", "userId", "accountName"]
                .iter()
                .any(|key| user.get(*key).is_some_and(|field| !field.is_null()))
    });
    !code_bad && has_user
}

/// 从 getCityPoiListSimple 响应里递归收集门店 ID（poiId / poiIdStr）
fn extract_pois(body: &str) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, field) in map {
                    if key == "poiId" || key == "poiIdStr" {
                        let id = match field {
                            Value::Number(number) => number.to_string(),
                            Value::String(text) => text.clone(),
                            _ => String::new(),
                        };
                        if !id.is_empty() && id != "0" && !out.contains(&id) {
                            out.push(id);
                        }
                    } else {
                        walk(field, out);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(value) = serde_json::from_str(body) {
        walk(&value, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_reply::HttpFailure;
    use crate::http_request::{HttpMethod, HttpRequest};
    use crate::notify::Notifier;
    use crate::site::{BASE, REFERER};
    use crate::store::ReviewFilter;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    /// 发出去的一个请求
    #[derive(Debug, Clone)]
    struct SentRequest {
        request_id: String,
        request: HttpRequest,
    }

    #[derive(Default)]
    struct FakeNet {
        sent: RefCell<Vec<SentRequest>>,
    }
    impl Transport for FakeNet {
        fn send(&self, request_id: &str, request: HttpRequest) {
            self.sent.borrow_mut().push(SentRequest {
                request_id: request_id.into(),
                request,
            });
        }
    }
    impl FakeNet {
        fn last(&self) -> SentRequest {
            self.sent.borrow().last().cloned().unwrap()
        }
        fn count(&self) -> usize {
            self.sent.borrow().len()
        }
        /// 最后一个请求是哪个接口
        fn api(&self) -> &'static str {
            let url = self.last().request.url;
            if url.contains("getUserInfo") {
                "whoami"
            } else if url.contains("getCityPoiListSimple") {
                "poi"
            } else if url.contains("queryMTFeedback") {
                "mt"
            } else if url.contains("queryDPFeedback") {
                "dp"
            } else {
                "?"
            }
        }
    }

    /// 把收到的提醒记下来
    struct Recorder(Arc<Mutex<Vec<Alert>>>);
    impl Notifier for Recorder {
        fn id(&self) -> &'static str {
            "toast"
        }
        fn send(&self, alert: &Alert) -> anyhow::Result<()> {
            self.0.lock().unwrap().push(alert.clone());
            Ok(())
        }
    }

    const MT: &str = include_str!("../tests/fixtures/mt_list.json");
    const DP: &str = include_str!("../tests/fixtures/dp_list.json");
    // 实测的 getUserInfo 已登录响应
    const WHO: &str = r#"{"user":{"id":100000001,"login":"demo_sub","bizacctid":100000001,"aclUserID":null,"userId":100000001}}"#;
    const POIS: &str =
        r#"{"data":{"data":[{"cityName":"武汉","poiList":[{"poiId":10000001,"poiName":"店"}]}]}}"#;
    /// 登录失效时 whoami 被跳到登录页
    const LOGIN_HTML: &str = "<!doctype html><title>登录</title>";
    const COOKIE: &str = "com.sankuai.meishi.fe.kdb-bsid=abc; _lxsdk=1";

    fn reply(request_id: &str, body: &str) -> HttpReply {
        HttpReply {
            request_id: request_id.into(),
            status: Some(200),
            body: body.into(),
            ..HttpReply::default()
        }
    }

    /// 测试用的宿主：假时钟 + 假网络
    struct Harness {
        poller: Poller,
        net: FakeNet,
        now: Instant,
        now_ms: i64,
        alerts: Arc<Mutex<Vec<Alert>>>,
    }
    impl Harness {
        fn with_store(store: Store, alerts: Arc<Mutex<Vec<Alert>>>) -> Harness {
            let now = Instant::now();
            let dispatcher = Dispatcher::new(vec![Box::new(Recorder(alerts.clone()))]);
            Harness {
                poller: Poller::new(Config::default(), store, dispatcher, now),
                net: FakeNet::default(),
                now,
                now_ms: 1_794_400_000_000,
                alerts,
            }
        }
        /// 已经登录过（有 cookie）
        fn new() -> Harness {
            let mut harness = Harness::with_store(
                Store::open_in_memory().unwrap(),
                Arc::new(Mutex::new(vec![])),
            );
            assert!(harness.poller.set_credentials(COOKIE, "UA/1", harness.now));
            harness
        }
        fn advance(&mut self, seconds: u64) {
            self.now += Duration::from_secs(seconds);
            self.now_ms += seconds as i64 * 1000;
            self.poller.tick(&self.net, self.now, self.now_ms);
        }
        fn feed(&mut self, reply: HttpReply) {
            self.poller.on_reply(&reply, self.now, self.now_ms);
        }
        /// 回应最后一个请求，再走 4 秒
        fn answer(&mut self, body: &str) {
            let request_id = self.net.last().request_id;
            self.feed(reply(&request_id, body));
            self.advance(4);
        }
        fn titles(&self) -> Vec<String> {
            self.alerts
                .lock()
                .unwrap()
                .iter()
                .map(|a| a.title.clone())
                .collect()
        }
        /// 回应最后一个请求一个 HTTP 状态码（正文为空），再走 4 秒
        fn answer_status(&mut self, code: u16) {
            let request_id = self.net.last().request_id;
            self.feed(HttpReply {
                status: Some(code),
                ..reply(&request_id, "")
            });
            self.advance(4);
        }
        /// 会话失效：接口全被跳到登录页（拿到 HTML）。列表 / 门店出错后会补问 whoami，也是 HTML → 掉线
        fn lose(&mut self) {
            for _ in 0..2 {
                if self.poller.status.login == Login::Out {
                    return;
                }
                self.answer(LOGIN_HTML);
            }
            assert_eq!(self.poller.status.login, Login::Out);
        }
        fn full_cycle(&mut self, mt: &str, dp: &str) {
            assert_ne!(self.net.api(), "whoami", "正常一轮不问 whoami");
            if self.net.api() == "poi" {
                self.answer(POIS);
            }
            assert_eq!(self.net.api(), "mt");
            self.answer(mt);
            assert_eq!(self.net.api(), "dp");
            self.answer(dp);
            // 点评样本 total=24 → 还有第 2 页，回一个空页结束翻页
            while self.poller.status.busy {
                assert!(
                    self.net
                        .last()
                        .request
                        .body
                        .unwrap()
                        .contains("\"pageNo\":2")
                );
                self.answer(r#"{"data":{"data":{"total":24,"feedbacks":[]}}}"#);
            }
            self.advance(1);
        }
        /// 最后一个请求的某个请求头
        fn last_header(&self, name: &str) -> Option<String> {
            self.net.last().request.header(name).map(String::from)
        }
    }

    #[test]
    fn requests_carry_credentials() {
        let mut harness = Harness::new();
        harness.advance(4);
        let whoami = harness.net.last().request;
        assert_eq!(whoami.method, HttpMethod::Get);
        assert_eq!(
            whoami.url,
            format!(
                "{BASE}/emis/gw/rpc/TFeedbackListNewService/getCityPoiListSimple?_tm={}",
                harness.now_ms
            )
        );
        assert_eq!(
            whoami.header("Cookie"),
            Some("_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc")
        );
        assert_eq!(whoami.header("User-Agent"), Some("UA/1"));
        assert_eq!(whoami.header("Referer"), Some(REFERER));
        assert_eq!(whoami.header("Content-Type"), None);
        harness.answer(POIS);
        let list = harness.net.last().request;
        assert_eq!(list.method, HttpMethod::Post);
        assert!(list.url.contains("queryMTFeedbackPCNew?_tm="));
        assert_eq!(list.header("Content-Type"), Some("application/json"));
        assert_eq!(list.header("Origin"), Some(BASE));
    }

    #[test]
    fn first_cycle_is_baseline_then_new_review_alerts() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        assert!(
            harness.titles().is_empty(),
            "首次只做基线：{:?}",
            harness.titles()
        );
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(!harness.poller.status.busy);
        assert_eq!(
            harness
                .poller
                .store
                .recent(100, ReviewFilter::BadOnly)
                .unwrap()
                .len(),
            4,
            "mt 3 条差评 + dp 1 条（2.5）"
        );

        // 第二轮：点评多了一条 1 星
        harness.advance(13 * 60);
        let dp2 = DP.replace("\"feedbacks\":[", "\"feedbacks\":[{\"addTime\":1794400000000,\"score\":1,\"feedbackId\":99,\"content\":\"太差\",\"replyCount\":0},");
        harness.full_cycle(MT, &dp2);
        assert_eq!(harness.titles(), vec!["点评 1★ 新差评".to_string()]);
        // 第三轮重复数据不再提醒
        harness.advance(13 * 60);
        harness.full_cycle(MT, &dp2);
        assert_eq!(harness.titles().len(), 1);
    }

    #[test]
    fn list_request_uses_window_and_poi() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.answer(POIS);
        let body = harness.net.last().request.body.unwrap();
        let request_body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(request_body["poiId"], "10000001");
        assert_eq!(request_body["starType"], "全部");
        let span =
            request_body["endTime"].as_i64().unwrap() - request_body["startTime"].as_i64().unwrap();
        assert_eq!(span, 48 * 3_600_000, "首次回看 48 小时");
    }

    #[test]
    fn paginates_by_total() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.answer(POIS);
        // 美团 total=45 → 需要 3 页
        let mt = MT.replace("\"total\":7", "\"total\":45");
        harness.answer(&mt);
        assert_eq!(harness.net.api(), "mt");
        assert!(
            harness
                .net
                .last()
                .request
                .body
                .unwrap()
                .contains("\"pageNo\":2")
        );
        harness.answer(&mt);
        assert!(
            harness
                .net
                .last()
                .request
                .body
                .unwrap()
                .contains("\"pageNo\":3")
        );
        harness.answer(&mt);
        assert_eq!(harness.net.api(), "dp");
    }

    #[test]
    fn without_credentials_waits_silently_then_starts() {
        // 新装 / 升级后第一次：没有 cookie → 直接等登录，不发请求、不提醒（哪怕以前成功检查过）
        let mut harness = Harness::with_store(
            Store::open_in_memory().unwrap(),
            Arc::new(Mutex::new(vec![])),
        );
        let _ = harness.poller.store.set_state("initialized", "1");
        harness.advance(4);
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(harness.poller.attention);
        harness.advance(30 * 60);
        assert_eq!(harness.net.count(), 0, "没有 cookie 不敲接口");
        assert!(harness.titles().is_empty());
        // 宿主从登录网页取到 cookie → 马上探测 → 恢复 → 开始检查
        assert!(
            !harness.poller.set_credentials("  ", "UA", harness.now),
            "空的不收"
        );
        assert!(harness.poller.set_credentials(COOKIE, "UA/2", harness.now));
        harness.advance(1);
        assert_eq!(harness.net.api(), "whoami");
        assert_eq!(harness.last_header("User-Agent").as_deref(), Some("UA/2"));
        harness.answer(WHO);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(harness.titles().is_empty(), "不是掉线恢复，不发「已恢复」");
        harness.advance(1);
        assert_eq!(
            harness.net.api(),
            "poi",
            "开始新一轮（还没门店缓存，先取门店）"
        );
        assert!(harness.poller.status.busy);
    }

    #[test]
    fn list_401_pauses_alerts_once_then_restores() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        harness.advance(13 * 60);
        assert_eq!(harness.net.api(), "mt", "有门店缓存：一上来就查列表");
        let count = harness.net.count();
        harness.answer_status(401); // 会话失效：列表接口直接说没登录
        assert_eq!(harness.net.count(), count, "明说没登录就不用再问 whoami");
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(harness.poller.attention);
        assert_eq!(harness.titles(), vec!["差评监控：需要重新登录".to_string()]);
        // 掉线期间只探测 whoami，而且慢慢来
        let count = harness.net.count();
        for _ in 0..60 {
            harness.advance(60);
        }
        let probes = harness.net.sent.borrow()[count..].to_vec();
        assert!(
            probes
                .iter()
                .all(|sent| sent.request.url.contains("getUserInfo"))
        );
        assert!(
            (10..=13).contains(&probes.len()),
            "一小时约 12 次（5 分钟一次）：{}",
            probes.len()
        );
        // 用户重新登录，宿主交来新 cookie → 马上探测 → 恢复并立即检查
        harness
            .poller
            .set_credentials("com.sankuai.meishi.fe.kdb-bsid=new", "", harness.now);
        harness.advance(1);
        assert_eq!(harness.net.api(), "whoami");
        assert_eq!(
            harness.last_header("Cookie").as_deref(),
            Some("com.sankuai.meishi.fe.kdb-bsid=new")
        );
        assert_eq!(
            harness.last_header("User-Agent").as_deref(),
            Some("UA/1"),
            "没给新 UA 就沿用旧的"
        );
        harness.answer(WHO);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(harness.titles().contains(&"差评监控：已恢复".to_string()));
        harness.advance(3);
        assert_eq!(
            harness.net.api(),
            "poi",
            "恢复后马上开始新一轮（会话变了，先重新取门店）"
        );
        assert!(harness.poller.status.busy);
    }

    #[test]
    fn odd_list_error_asks_whoami_before_blaming_api() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        // 接口回了个看不懂的东西：先问 whoami；登录还在 → 算接口出错，不算掉线
        harness.advance(13 * 60);
        harness.answer(r#"{"code":500,"msg":"系统繁忙"}"#);
        assert_eq!(harness.net.api(), "whoami");
        harness.answer(WHO);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(!harness.poller.status.busy, "这一轮作废，等退避后重试");
        assert!(harness.poller.status.message.contains("接口"));
        // 会话过期被跳到登录页（200 + HTML）：whoami 也是 HTML → 掉线
        harness.poller.check_now(harness.now);
        harness.advance(1);
        harness.lose();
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
        harness.answer(LOGIN_HTML); // 登录跳转还没走完，cookie 暂时无效
        let count = harness.net.count();
        harness.advance(16);
        assert_eq!(
            harness.net.count(),
            count + 1,
            "刚交来 cookie 的几分钟里 15 秒重试一次"
        );
    }

    #[test]
    fn login_lost_alert_survives_restart() {
        // 掉线 → 进程被杀 → 重启后 cookie 仍失效：不再重复提醒
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("d.db");
        let alerts = Arc::new(Mutex::new(vec![]));
        let open = || Harness::with_store(Store::open(&database).unwrap(), alerts.clone());
        let mut harness = open();
        let _ = harness.poller.store.set_state("initialized", "1");
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.advance(4);
        harness.lose();
        assert_eq!(alerts.lock().unwrap().len(), 1);
        drop(harness);
        for _ in 0..3 {
            let mut harness = open();
            assert!(
                harness.poller.has_credentials(),
                "cookie 存在库里，重启后还在"
            );
            harness.advance(4);
            harness.lose();
        }
        assert_eq!(alerts.lock().unwrap().len(), 1, "重启 3 次只提醒过 1 次");

        // 再重启时已经登录好了 → 发「已恢复」并清标记；之后再掉线要重新提醒
        let mut harness = open();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        assert_eq!(harness.poller.status.login, Login::In);
        harness.advance(13 * 60);
        harness.lose();
        let titles: Vec<String> = alerts
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.title.clone())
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
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("d.db");
        let alerts = Arc::new(Mutex::new(vec![]));
        let mut harness = Harness::with_store(Store::open(&database).unwrap(), alerts.clone());
        let _ = harness.poller.store.set_state("initialized", "1");
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.poller.logout(harness.now, 0);
        assert_eq!(harness.poller.status.login, Login::Out);
        assert!(!harness.poller.has_credentials());
        harness.advance(30 * 60);
        assert_eq!(harness.net.count(), 0);
        drop(harness);
        let mut harness = Harness::with_store(Store::open(&database).unwrap(), alerts.clone());
        assert!(
            !harness.poller.has_credentials(),
            "退出后库里的 cookie 也清掉了"
        );
        harness.advance(4);
        assert!(
            alerts.lock().unwrap().is_empty(),
            "主动退出不提醒，重启后也不提醒"
        );

        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.advance(1);
        harness.answer(WHO);
        assert_eq!(harness.poller.status.login, Login::In);
        assert!(alerts.lock().unwrap().is_empty(), "重新登录不发「已恢复」");

        harness.advance(1);
        harness.lose();
        let titles: Vec<String> = alerts
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.title.clone())
            .collect();
        assert_eq!(titles, ["差评监控：需要重新登录"]);
    }

    const POIS2: &str = r#"{"data":{"data":[{"cityName":"武汉","poiList":[{"poiId":20000002,"poiName":"另一家店"}]}]}}"#;
    const COOKIE2: &str = "com.sankuai.meishi.fe.kdb-bsid=other; _lxsdk=1";

    fn poi_of(harness: &Harness) -> String {
        let request_body: Value =
            serde_json::from_str(&harness.net.last().request.body.unwrap()).unwrap();
        request_body["poiId"].as_str().unwrap().to_string()
    }

    #[test]
    fn new_session_refetches_pois() {
        // 换账号（会话变了）：缓存的门店可能是上一个账号的，要重新取
        let mut harness = Harness::new();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        harness.poller.logout(harness.now, harness.now_ms);
        harness.poller.set_credentials(COOKIE2, "UA", harness.now);
        harness.advance(1);
        harness.answer(WHO);
        assert_eq!(harness.net.api(), "poi");
        harness.answer(POIS2);
        assert_eq!(poi_of(&harness), "20000002");
    }

    #[test]
    fn same_session_keeps_cached_pois() {
        // 会话没变、只是埋点 cookie 变了：门店缓存照用
        let mut harness = Harness::new();
        harness.advance(4);
        harness.full_cycle(MT, DP);
        harness.poller.set_credentials(
            "com.sankuai.meishi.fe.kdb-bsid=abc; _lxsdk=2",
            "UA/1",
            harness.now,
        );
        harness.poller.check_now(harness.now);
        harness.advance(1);
        assert_eq!(harness.net.api(), "mt");
    }

    #[test]
    fn new_session_while_running_drops_old_replies() {
        // 正在用旧账号取门店时换了账号：旧账号的回音不能写进缓存，马上用新账号重来
        let mut harness = Harness::new();
        harness.advance(4);
        let old = harness.net.last().request_id;
        harness.poller.set_credentials(COOKIE2, "UA", harness.now);
        harness.feed(reply(&old, POIS));
        assert!(harness.poller.cached_pois().is_empty());
        harness.advance(1);
        assert_eq!(harness.net.api(), "poi");
        assert!(
            harness
                .last_header("Cookie")
                .as_deref()
                .unwrap()
                .contains("bsid=other")
        );
    }

    #[test]
    fn logout_while_running_drops_pending_reply() {
        let mut harness = Harness::new();
        harness.advance(4);
        let request_id = harness.net.last().request_id;
        harness.poller.logout(harness.now, 0);
        // 退出前发出的请求晚到了：不应把状态改回已登录
        harness.feed(reply(&request_id, WHO));
        assert_eq!(harness.poller.status.login, Login::Out);
    }

    #[test]
    fn set_cookie_in_replies_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("d.db");
        let alerts = Arc::new(Mutex::new(vec![]));
        let mut harness = Harness::with_store(Store::open(&database).unwrap(), alerts.clone());
        harness.poller.set_credentials(COOKIE, "UA", harness.now);
        harness.advance(4);
        let request_id = harness.net.last().request_id;
        harness.feed(HttpReply {
            set_cookie: vec!["_lxsdk=2; Path=/".into(), "fresh=1; Max-Age=86400".into()],
            ..reply(&request_id, POIS)
        });
        harness.advance(4);
        assert_eq!(
            harness.last_header("Cookie").as_deref(),
            Some("_lxsdk=2; com.sankuai.meishi.fe.kdb-bsid=abc; fresh=1")
        );
        drop(harness);
        let harness = Harness::with_store(Store::open(&database).unwrap(), alerts);
        assert!(
            harness.poller.credentials.header().contains("fresh=1"),
            "续发的 cookie 存进了库"
        );
        assert!(
            !harness
                .poller
                .store
                .get_state(CREDENTIALS_KEY)
                .unwrap()
                .unwrap()
                .contains("bsid"),
            "库里不是明文（Windows 上）或至少是编码过的"
        );
    }

    #[test]
    fn timeouts_back_off_and_alert_after_three() {
        let mut harness = Harness::new();
        harness.advance(4);
        for i in 0..3 {
            assert_eq!(harness.net.api(), "poi");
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
        harness.advance(4);
        let request_id = harness.net.last().request_id;
        harness.feed(HttpReply {
            request_id,
            error: Some(HttpFailure::Network),
            ..HttpReply::default()
        });
        assert!(harness.poller.status.message.contains("网络"));
        assert_ne!(harness.poller.status.login, Login::Out, "断网不等于掉线");
        assert!(!harness.poller.status.busy);
    }

    #[test]
    fn bad_shape_counts_as_failure() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.answer(POIS);
        harness.answer(r#"{"code":500,"msg":"x"}"#);
        harness.answer(WHO);
        assert!(harness.poller.status.message.contains("接口"));
        assert!(!harness.poller.status.busy);
        // 正文里明说没登录（303 / 401）：直接算掉线
        harness.poller.check_now(harness.now);
        harness.advance(1);
        harness.answer(r#"{"status":303,"message":"您尚未登录"}"#);
        assert_eq!(harness.poller.status.login, Login::Out);
    }

    #[test]
    fn stale_reply_ignored() {
        let mut harness = Harness::new();
        harness.advance(4);
        harness.feed(reply("r999", WHO));
        assert!(harness.poller.status.busy, "不认识的 reqId 不影响当前轮");
    }

    #[test]
    fn whoami_and_pois_parsing() {
        assert!(whoami_ok(&reply("x", WHO)));
        assert!(whoami_ok(&reply(
            "x",
            r#"{"data":{"accountName":"a"},"code":0}"#
        )));
        assert!(!whoami_ok(&reply("x", r#"{"code":401,"data":null}"#)));
        assert!(!whoami_ok(&reply("x", r#"{"user":null}"#)));
        assert!(!whoami_ok(&reply("x", r#"{"user":{}}"#)));
        assert!(!whoami_ok(&reply("x", LOGIN_HTML)));
        assert!(!whoami_ok(&HttpReply {
            status: Some(302),
            ..reply("x", WHO)
        }));
        assert_eq!(extract_pois(POIS), vec!["10000001".to_string()]);
        assert_eq!(
            extract_pois(r#"{"a":[{"poiIdStr":"1"},{"poiId":1},{"poiId":2}]}"#),
            vec!["1".to_string(), "2".to_string()]
        );
    }
}
