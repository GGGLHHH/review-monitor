//! rm-core 的 UniFFI 门面：给安卓（Kotlin）用。
//!
//! 接口请求由 Rust 直接发（rm-core 的 http 模块，和电脑版同一套），不经过 WebView。
//! Kotlin 只做两件事：提供一个能发系统通知的 [`Host`]；需要登录时开 WebView 让用户登录，
//! 登录完把 cookie 交给 [`Engine::set_credentials`]，然后就可以把 WebView 销毁。
//! 主线程上定时调 `tick()` 驱动轮询。业务逻辑全部在 rm-core 里。
use chrono::Local;
use rm_core::activation::Activation;
use rm_core::call::Call;
use rm_core::client::Client;
use rm_core::config::{Config, LoadedConfig};
use rm_core::feedback::Feedback;
use rm_core::feedback_page::FeedbackPage;
use rm_core::http_reply::{HttpFailure, HttpReply};
use rm_core::login::Login;
use rm_core::notify::{Alert, AlertKind, Dispatcher, Notifier};
use rm_core::poller::Poller;
use rm_core::stars::{self, fmt_star};
use rm_core::store::{ReviewFilter, Store};
use rm_core::thread_transport::ThreadTransport;
use rm_core::{Platform, ReviewKey, filter_group, reply, site};
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::Instant;
use std::{fs, mem};
use tracing_appender::rolling;

uniffi::setup_scaffolding!();

// ---------------- Kotlin 实现的宿主 ----------------

/// 宿主能力。可能在持锁时被调用，实现里**不要**同步回调 Engine。
#[uniffi::export(with_foreign)]
pub trait Host: Send + Sync {
    /// 发一条系统通知。返回 false 表示没发出去（会按发件箱规则重试）
    fn notify(&self, alert: AlertInfo) -> bool;
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct AlertInfo {
    /// new_bad_review / login_lost / login_restored / api_error
    pub kind: String,
    pub title: String,
    pub body: String,
    /// 点通知打开的链接（review-monitor://...），交给 [`parse_launch`] 解析
    pub launch_uri: String,
    /// 同一条评价重复通知时用它覆盖，系统通知用空串
    pub review_key: String,
}

fn kind_name(kind: AlertKind) -> &'static str {
    match kind {
        AlertKind::NewBadReview => "new_bad_review",
        AlertKind::LoginLost => "login_lost",
        AlertKind::LoginRestored => "login_restored",
        AlertKind::ApiError => "api_error",
    }
}

impl From<&Alert> for AlertInfo {
    fn from(alert: &Alert) -> Self {
        Self {
            kind: kind_name(alert.kind).into(),
            title: alert.title.clone(),
            body: alert.body.clone(),
            launch_uri: Activation::from(alert).uri(),
            review_key: alert.review_key.clone().unwrap_or_default(),
        }
    }
}

/// rm-core 的 Notifier → Kotlin 的系统通知。id 沿用 "toast"（系统通知），两端配置文件通用。
struct HostNotifier(Arc<dyn Host>);
impl Notifier for HostNotifier {
    fn id(&self) -> &'static str {
        "toast"
    }
    fn send(&self, alert: &Alert) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.0.notify(alert.into()),
            "系统通知没有发出（可能没有通知权限）"
        );
        Ok(())
    }
}

// ---------------- 给界面的数据 ----------------

#[derive(uniffi::Record, Debug, Clone)]
pub struct StatusInfo {
    /// 0 检测中 1 已登录 2 需要登录
    pub login: i32,
    pub busy: bool,
    pub message: String,
    /// 「上次成功 11-12 13:00」，没有为空
    pub last_ok: String,
    /// 上次成功的时间戳（毫秒），没有为 0。用来统计保活情况
    pub last_ok_ms: i64,
    /// 距下次检查的秒数，-1 表示没有计划（掉线暂停等）
    pub next_in_secs: i64,
    /// 顶部提示（配置文件损坏回退、通知多次失败等），没有为空
    pub banner: String,
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct ReviewRow {
    pub key: String,
    /// 美团 / 点评
    pub platform: String,
    pub is_mt: bool,
    /// 「2.5★」
    pub star: String,
    pub time: String,
    pub content: String,
    pub source: String,
    pub replied: bool,
    pub bad: bool,
    pub read: bool,
}

// ---------------- 评价页（按网页版筛选直接查经营宝）----------------

/// 一组筛选（回复状态 / 星级 / 来源 / 用户 / 时间），options 就是发给接口的值
#[derive(uniffi::Record, Debug, Clone)]
pub struct FilterGroupInfo {
    pub key: String,
    pub label: String,
    pub options: Vec<String>,
    pub default_value: String,
}

/// 网页星级档位 band（「全部」「中差评」…）里能细筛哪几星
#[uniffi::export]
#[must_use]
pub fn review_star_options(is_mt: bool, band: String) -> Vec<u8> {
    let platform = if is_mt {
        Platform::Meituan
    } else {
        Platform::Dianping
    };
    stars::stars_in_band(platform, &band)
}

/// 该平台网页版上的筛选项（顺序同网页）
#[uniffi::export]
#[must_use]
pub fn review_filters(is_mt: bool) -> Vec<FilterGroupInfo> {
    let platform = if is_mt {
        Platform::Meituan
    } else {
        Platform::Dianping
    };
    filter_group::filter_groups(platform)
        .into_iter()
        .map(|group| FilterGroupInfo {
            key: group.key.into(),
            label: group.label.into(),
            options: group.options.into_iter().map(String::from).collect(),
            default_value: group.default.into(),
        })
        .collect()
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct ReviewQuery {
    pub is_mt: bool,
    /// 从 1 开始
    pub page: u32,
    /// filterKey → 选中的值；没给的按默认
    pub filters: HashMap<String, String>,
    /// 只看这几星（1~5，半星归低一档）；空 = 不细筛。网页版没有这个，拉回来后本地筛
    pub stars: Vec<u8>,
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct ReplyInfo {
    pub reply_id: i64,
    pub follow_id: i64,
    pub from_merchant: bool,
    pub name: String,
    pub content: String,
    pub time: String,
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct FeedbackInfo {
    pub key: String,
    pub is_mt: bool,
    pub feedback_id: i64,
    pub user_name: String,
    /// 「2.5★」
    pub star: String,
    pub star_value: f32,
    pub sub_scores: String,
    pub time: String,
    pub content: String,
    /// 缩略图
    pub pictures: Vec<String>,
    /// 大图（和 pictures 一一对应）
    pub pictures_full: Vec<String>,
    pub video_count: u32,
    pub source: String,
    pub deal_name: String,
    pub returned_customer: bool,
    pub replied: bool,
    pub replies: Vec<ReplyInfo>,
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct FeedbackPageInfo {
    pub total: u32,
    pub page: u32,
    pub page_size: u32,
    /// 这一页接口实际返回了几条（细筛后 items 可能更少，翻页按这个算）
    pub scanned: u32,
    pub items: Vec<FeedbackInfo>,
}

impl From<Feedback> for FeedbackInfo {
    fn from(feedback: Feedback) -> Self {
        Self {
            key: feedback.key,
            is_mt: feedback.platform == Platform::Meituan,
            feedback_id: feedback.feedback_id,
            user_name: feedback.user_name,
            star: format!("{}★", fmt_star(feedback.star)),
            star_value: feedback.star,
            sub_scores: feedback.sub_scores,
            time: feedback.time,
            content: feedback.content,
            pictures: feedback.pictures,
            pictures_full: feedback.pictures_full,
            video_count: feedback.video_count,
            source: feedback.source,
            deal_name: feedback.deal_name,
            returned_customer: feedback.returned_customer,
            replied: feedback.replied,
            replies: feedback
                .replies
                .into_iter()
                .map(|reply| ReplyInfo {
                    reply_id: reply.reply_id,
                    follow_id: reply.follow_id,
                    from_merchant: reply.from_merchant,
                    name: reply.name,
                    content: reply.content,
                    time: reply.time,
                })
                .collect(),
        }
    }
}

/// 设置页的全部配置项（和电脑版设置页一一对应）
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct Settings {
    pub interval_minutes: u32,
    pub jitter_percent: u32,
    pub overlap_minutes: u32,
    pub first_run_lookback_hours: u32,
    pub max_pages: u32,
    pub meituan_max_star: f32,
    pub dianping_max_star: f32,
    pub meituan_on: bool,
    pub dianping_on: bool,
    pub only_unreplied: bool,
    pub alert_existing_on_first_run: bool,
    pub notify_on: bool,
}

impl From<&Config> for Settings {
    fn from(config: &Config) -> Self {
        Self {
            interval_minutes: config.poll.interval_minutes,
            jitter_percent: config.poll.jitter_percent,
            overlap_minutes: config.poll.overlap_minutes,
            first_run_lookback_hours: config.poll.first_run_lookback_hours,
            max_pages: config.poll.max_pages,
            meituan_max_star: config.rules.meituan_max_star,
            dianping_max_star: config.rules.dianping_max_star,
            meituan_on: config.rules.platforms.contains(&Platform::Meituan),
            dianping_on: config.rules.platforms.contains(&Platform::Dianping),
            only_unreplied: config.rules.only_unreplied,
            alert_existing_on_first_run: config.rules.alert_existing_on_first_run,
            notify_on: config.notify.enabled.iter().any(|n| n == "toast"),
        }
    }
}

fn apply_settings(base: &Config, settings: &Settings) -> Config {
    let mut config = base.clone();
    config.poll.interval_minutes = settings.interval_minutes;
    config.poll.jitter_percent = settings.jitter_percent;
    config.poll.overlap_minutes = settings.overlap_minutes;
    config.poll.first_run_lookback_hours = settings.first_run_lookback_hours;
    config.poll.max_pages = settings.max_pages;
    config.rules.meituan_max_star = (settings.meituan_max_star * 2.0).round() / 2.0;
    config.rules.dianping_max_star = (settings.dianping_max_star * 2.0).round() / 2.0;
    config.rules.platforms = Platform::ALL
        .into_iter()
        .filter(|platform| match platform {
            Platform::Meituan => settings.meituan_on,
            Platform::Dianping => settings.dianping_on,
        })
        .collect();
    config.rules.only_unreplied = settings.only_unreplied;
    config.rules.alert_existing_on_first_run = settings.alert_existing_on_first_run;
    config.notify.enabled.retain(|n| n != "toast");
    if settings.notify_on {
        config.notify.enabled.insert(0, "toast".into());
    }
    config
}

/// 点通知打开的链接解析结果
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct Launch {
    /// open / backend / review
    pub kind: String,
    /// kind=review 时是评价 key（dp:123），否则为空
    pub review_key: String,
}

/// 解析 review-monitor:// 链接；不是本程序的链接返回 None
#[uniffi::export]
#[must_use]
pub fn parse_launch(uri: String) -> Option<Launch> {
    let activation: Activation = uri.parse().ok()?;
    Some(launch_of(&activation))
}

/// 列表里点卡片：和点通知走同一条路
#[uniffi::export]
#[must_use]
pub fn launch_for_review(key: String) -> Option<Launch> {
    let review_key: ReviewKey = key.parse().ok()?;
    Some(launch_of(&Activation::Review(review_key)))
}

fn launch_of(activation: &Activation) -> Launch {
    match activation {
        Activation::Open => Launch {
            kind: "open".into(),
            review_key: String::new(),
        },
        // backend：去登录
        Activation::Backend => Launch {
            kind: "backend".into(),
            review_key: String::new(),
        },
        Activation::Review(key) => Launch {
            kind: "review".into(),
            review_key: key.to_string(),
        },
    }
}

/// 登录网页的起始地址（没登录会跳到登录页，登录完跳回经营宝后台）
#[uniffi::export]
#[must_use]
pub fn start_url() -> String {
    site::START_URL.into()
}

/// 不改配置，只校验；返回中文错误，合法返回空列表
#[uniffi::export]
#[must_use]
pub fn validate_settings(s: Settings) -> Vec<String> {
    apply_settings(&Config::default(), &s)
        .validate()
        .err()
        .unwrap_or_default()
}

#[uniffi::export]
#[must_use]
pub fn default_settings() -> Settings {
    (&Config::default()).into()
}

// ---------------- Engine ----------------

#[derive(Debug, uniffi::Error)]
pub enum EngineError {
    Failed { msg: String },
}

impl Error for EngineError {}
impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Failed { msg } => f.write_str(msg),
        }
    }
}
impl From<anyhow::Error> for EngineError {
    fn from(e: anyhow::Error) -> Self {
        EngineError::Failed {
            msg: format!("{e:#}"),
        }
    }
}

struct Inner {
    poller: Poller,
    net: ThreadTransport,
    host: Arc<dyn Host>,
    config_path: PathBuf,
    config_warning: Option<String>,
}

impl Inner {
    /// 从数据目录读配置、打开数据库。要紧的状态都在磁盘上，内存里的随时可以丢掉重建
    fn open(directory: &Path, host: Arc<dyn Host>) -> anyhow::Result<Self> {
        let config_path = directory.join("config.toml");
        let LoadedConfig {
            config,
            warning: config_warning,
        } = Config::load_or_default(&config_path);
        if let Some(warning) = &config_warning {
            tracing::warn!("{warning}");
        }
        let store = Store::open(&directory.join("data.db"))?;
        let dispatcher = build_dispatcher(&config, &host);
        let poller = Poller::new(config, store, dispatcher, mono_now());
        Ok(Self {
            poller,
            net: ThreadTransport::default(),
            host,
            config_path,
            config_warning,
        })
    }
}

#[derive(uniffi::Object)]
pub struct Engine {
    inner: Mutex<Inner>,
    /// 锁中毒后从这里重建 Inner
    data_directory: PathBuf,
    host: Arc<dyn Host>,
    /// 评价页的查询用：在调用方的线程里同步发，不经过轮询，也不占着 inner 的锁
    client: Client,
}

const BROWSE_PAGE_SIZE: u32 = 20;

/// 轮询用的单调时钟。安卓上 Instant 走 CLOCK_MONOTONIC，深睡时不走；
/// 这里按 CLOCK_BOOTTIME（含睡眠时间）推算，熄屏几分钟后醒来，到点的检查马上就会开始。
fn mono_now() -> Instant {
    use std::sync::OnceLock;
    use std::time::Duration;
    /// 第一次调用时记下的两个时钟读数，之后都按 BOOTTIME 走过的时间往 instant 上加
    #[derive(Clone, Copy)]
    struct ClockOrigin {
        instant: Instant,
        boottime: Option<Duration>,
    }
    static ORIGIN: OnceLock<ClockOrigin> = OnceLock::new();
    #[cfg_attr(
        target_os = "android",
        expect(unsafe_code, reason = "CLOCK_BOOTTIME 只能用 libc 读")
    )]
    fn boottime() -> Option<Duration> {
        #[cfg(target_os = "android")]
        {
            let mut time = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: time 是本函数里的可写变量，clock_gettime 只往里写一个 timespec
            if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } == 0 {
                return Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
            }
        }
        None
    }
    let origin = *ORIGIN.get_or_init(|| ClockOrigin {
        instant: Instant::now(),
        boottime: boottime(),
    });
    match (origin.boottime, boottime()) {
        (Some(start), Some(current)) => origin.instant + current.saturating_sub(start),
        _ => Instant::now(),
    }
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn build_dispatcher(config: &Config, host: &Arc<dyn Host>) -> Dispatcher {
    let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
    if config.notify.enabled.iter().any(|n| n == "toast") {
        notifiers.push(Box::new(HostNotifier(host.clone())));
    }
    Dispatcher::new(notifiers)
}

static LOG: Once = Once::new();

fn init_logging(directory: &Path) {
    LOG.call_once(|| {
        use tracing_subscriber::prelude::*;
        use tracing_subscriber::{EnvFilter, fmt};
        let filter = EnvFilter::new("info,rm_core=debug,rm_ffi=debug");
        let file = rolling::Builder::new()
            .rotation(rolling::Rotation::DAILY)
            .filename_prefix("review-monitor")
            .filename_suffix("log")
            .max_log_files(14)
            .build(directory.join("logs"))
            .ok()
            .map(|a| fmt::layer().with_writer(Mutex::new(a)).with_ansi(false));
        let registry = tracing_subscriber::registry().with(filter).with(file);
        #[cfg(target_os = "android")]
        let registry = registry.with(
            paranoid_android::layer("RM.Core")
                .with_ansi(false)
                .without_time(),
        );
        let _ = registry.try_init();
    });
}

fn fail(message: &str) -> EngineError {
    EngineError::Failed {
        msg: message.into(),
    }
}

impl Engine {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        if let Ok(guard) = self.inner.lock() {
            return guard;
        }
        // 某次调用持锁时 panic 了：里面的状态可能只改了一半，不读它。评价、发件箱、登录 cookie、配置都在磁盘上，
        // 整份从磁盘重建；丢掉的只是进行中的这一轮检查，下一拍重新开始。重建也失败就再 panic，下次调用再试
        tracing::error!("Engine 的锁中毒了（之前有调用 panic），从磁盘重建状态");
        self.inner.clear_poison();
        let mut guard = self
            .inner
            .lock()
            .expect("刚清掉中毒标记，没有别的调用会在这一瞬间 panic");
        match Inner::open(&self.data_directory, self.host.clone()) {
            Ok(fresh) => *guard = fresh,
            Err(e) => panic!("从磁盘重建 Engine 失败: {e:#}"),
        }
        guard
    }

    /// 评价页自己发的请求：拿一份当前 cookie，在调用方线程里同步发（不占着锁），
    /// 回来后把续发的 cookie 记下；没登录、登录失效、网络错误都在这里变成中文错误。
    fn direct(
        &self,
        request_id: &str,
        make: impl FnOnce(&Inner) -> Result<Call, EngineError>,
    ) -> Result<HttpReply, EngineError> {
        let request = {
            let inner = self.lock();
            if !inner.poller.has_credentials() {
                return Err(fail("还没登录"));
            }
            make(&inner)?.to_http(inner.poller.credentials(), now_ms())
        };
        let reply = self.client.call(request_id, &request);
        {
            // 请求编号对不上轮询的，on_reply 只会记 cookie，不影响轮询
            let mut inner = self.lock();
            inner.poller.on_reply(&reply, mono_now(), now_ms());
            if reply.error.is_none() && reply.is_login_lost() {
                inner.poller.check_now(mono_now());
                return Err(fail("登录已失效，正在重新检查登录"));
            }
        }
        match reply.error {
            Some(HttpFailure::Timeout) => Err(fail("经营宝没有响应（超时），稍后再试")),
            Some(HttpFailure::Network) => Err(fail("连不上经营宝，检查一下网络")),
            None => Ok(reply),
        }
    }
}

#[uniffi::export]
impl Engine {
    /// data_dir：应用私有目录（Context.filesDir），里面放 config.toml、data.db、logs/
    #[uniffi::constructor]
    pub fn new(data_dir: String, host: Arc<dyn Host>) -> Result<Arc<Self>, EngineError> {
        let directory = PathBuf::from(data_dir);
        fs::create_dir_all(&directory).map_err(anyhow::Error::from)?;
        init_logging(&directory);
        let inner = Inner::open(&directory, host.clone())?;
        tracing::info!("Engine 启动，数据目录 {}", directory.display());
        Ok(Arc::new(Self {
            inner: Mutex::new(inner),
            data_directory: directory,
            host,
            client: Client::default(),
        }))
    }

    /// 评价页：按网页版的筛选查一页评价（只读）。**会阻塞到接口返回（最长 15 秒），要在后台线程里调。**
    /// 没登录、登录失效、网络错误都以中文错误返回；登录失效时顺便让监控马上复查登录。
    pub fn fetch_reviews(&self, q: ReviewQuery) -> Result<FeedbackPageInfo, EngineError> {
        let platform = if q.is_mt {
            Platform::Meituan
        } else {
            Platform::Dianping
        };
        let page = q.page.max(1);
        let mut stars = q.stars.clone();
        stars.sort_unstable();
        stars.dedup();
        stars.retain(|star| (1..=5).contains(star));
        let reply = self.direct("browse", |inner| {
            let Some(poi) = inner.poller.cached_pois().into_iter().next() else {
                return Err(fail("还没取到门店，等第一次检查完成再试"));
            };
            let mut picked: BTreeMap<String, String> = q.filters.into_iter().collect();
            let band = picked
                .get("starType")
                .cloned()
                .unwrap_or_else(|| "全部".into());
            picked.insert(
                "starType".into(),
                stars::star_band_for(platform, &band, &stars),
            );
            let body = filter_group::list_body(
                platform,
                &poi,
                page,
                BROWSE_PAGE_SIZE,
                &picked,
                Local::now(),
            );
            Ok(Call::List { platform, body })
        })?;
        if reply.status != Some(200) {
            return Err(fail(&format!(
                "经营宝返回错误（HTTP {}）",
                reply.status.unwrap_or(0)
            )));
        }
        let feedback_page = FeedbackPage::from_json(platform, &reply.body, Local::now())
            .map_err(|e| fail(&e.to_string()))?;
        let scanned = feedback_page.items.len() as u32;
        let items = feedback_page.items.into_iter().filter(|feedback| {
            stars.is_empty() || stars.contains(&stars::star_bucket(feedback.star))
        });
        Ok(FeedbackPageInfo {
            total: feedback_page.total,
            page,
            page_size: BROWSE_PAGE_SIZE,
            scanned,
            items: items.map(Into::into).collect(),
        })
    }

    /// 回复一条评价（key 形如 `dp:3550270840`）。**写操作，回复会公开显示在美团 / 点评上**，
    /// 只能由用户在评价页亲手点「发送」触发。会阻塞到接口返回，要在后台线程里调。成功返回空，失败返回中文原因。
    pub fn reply_review(&self, key: String, content: String) -> Result<(), EngineError> {
        let review_key: ReviewKey = key.parse().map_err(|_| fail("评价编号不对"))?;
        let body = reply::reply_body(review_key, &content).map_err(|e| fail(&e))?;
        let outcome = self.direct("reply", |_| Ok(Call::Reply { body }))?;
        reply::reply_outcome(outcome.status, &outcome.body).map_err(|e| fail(&e))?;
        tracing::info!("已回复评价 {key}（{} 字）", content.trim().chars().count());
        Ok(())
    }

    /// 主线程上每 0.5–1 秒调一次：收已经回来的接口结果，到点了就发下一个请求（请求在后台线程里跑，不阻塞）
    pub fn tick(&self) {
        let mut inner = self.lock();
        let Inner { poller, net, .. } = &mut *inner;
        let now = mono_now();
        let wall_clock_ms = now_ms();
        for reply in net.drain() {
            poller.on_reply(&reply, now, wall_clock_ms);
        }
        poller.tick(net, now, wall_clock_ms);
    }

    /// 登录网页里取到的 cookie（`CookieManager.getCookie` 的原样输出，含 httpOnly）和网页的 UA。
    /// 空的不收，返回 false。掉线状态下会马上用它探测登录。
    pub fn set_credentials(&self, cookie_header: String, user_agent: String) -> bool {
        self.lock()
            .poller
            .set_credentials(&cookie_header, &user_agent, mono_now())
    }

    /// 有没有保存的登录 cookie（没有就得开登录网页）
    pub fn has_credentials(&self) -> bool {
        self.lock().poller.has_credentials()
    }

    pub fn check_now(&self) {
        self.lock().poller.check_now(mono_now());
    }

    /// 主动退出登录：丢掉保存的 cookie，监控暂停、不发提醒。网页里的 cookie 由界面清掉
    pub fn logout(&self) {
        self.lock().poller.logout(mono_now(), now_ms());
    }

    pub fn status(&self) -> StatusInfo {
        let inner = self.lock();
        let status = &inner.poller.status;
        let mut banner = inner.config_warning.clone().unwrap_or_default();
        if let Ok(count) = inner.poller.store.gave_up_count()
            && count > 0
        {
            if !banner.is_empty() {
                banner.push_str("  ");
            }
            let _ = write!(banner, "有 {count} 条通知多次发送失败已放弃。");
        }
        StatusInfo {
            login: match status.login {
                Login::Unknown => 0,
                Login::In => 1,
                Login::Out => 2,
            },
            busy: status.busy,
            message: status.message.clone(),
            last_ok: status
                .last_ok
                .map(|at| format!("上次成功 {}", at.format("%m-%d %H:%M")))
                .unwrap_or_default(),
            last_ok_ms: status.last_ok.map_or(0, |at| at.timestamp_millis()),
            next_in_secs: match (status.login, status.next_at) {
                (Login::Out, _) | (_, None) => -1,
                (_, Some(at)) => at.saturating_duration_since(mono_now()).as_secs() as i64,
            },
            banner,
        }
    }

    /// 列表；only_bad=true 只看差评
    pub fn reviews(&self, only_bad: bool, limit: u32) -> Vec<ReviewRow> {
        let filter = if only_bad {
            ReviewFilter::BadOnly
        } else {
            ReviewFilter::All
        };
        let inner = self.lock();
        inner
            .poller
            .store
            .recent(limit, filter)
            .unwrap_or_default()
            .into_iter()
            .map(|stored| {
                let review = stored.review;
                ReviewRow {
                    key: review.key,
                    platform: review.platform.label().into(),
                    is_mt: review.platform == Platform::Meituan,
                    star: format!("{}★", fmt_star(review.star)),
                    time: review.add_time.format("%m-%d %H:%M").to_string(),
                    content: review.content,
                    source: review.source,
                    replied: review.replied,
                    bad: stored.is_bad,
                    read: stored.read,
                }
            })
            .collect()
    }

    pub fn unread_count(&self) -> u32 {
        self.lock().poller.store.unread_bad_count().unwrap_or(0)
    }

    pub fn set_read(&self, key: String, read: bool) {
        let mut inner = self.lock();
        let result = if read {
            inner.poller.store.mark_read(&key)
        } else {
            inner.poller.store.mark_unread(&key)
        };
        if let Err(e) = result {
            tracing::warn!("改已读失败 {key}: {e:#}");
        }
        inner.poller.list_dirty = true;
    }

    pub fn mark_all_read(&self) {
        let mut inner = self.lock();
        let _ = inner.poller.store.mark_all_read();
        inner.poller.list_dirty = true;
    }

    /// 列表要不要刷新（取一次就清掉）
    pub fn take_list_dirty(&self) -> bool {
        mem::take(&mut self.lock().poller.list_dirty)
    }

    /// 掉线等需要用户处理（取一次就清掉）：界面应切到登录页
    pub fn take_attention(&self) -> bool {
        mem::take(&mut self.lock().poller.attention)
    }

    pub fn settings(&self) -> Settings {
        self.lock().poller.config().into()
    }

    /// 保存设置；成功返回空串，失败返回中文原因（不保存）
    pub fn save_settings(&self, s: Settings) -> String {
        let mut inner = self.lock();
        let config = apply_settings(inner.poller.config(), &s);
        match config.save(&inner.config_path) {
            Ok(()) => {
                let dispatcher = build_dispatcher(&config, &inner.host);
                inner.poller.set_config(config, dispatcher, mono_now());
                inner.config_warning = None;
                tracing::info!("设置已保存");
                String::new()
            }
            Err(e) => format!("{e:#}"),
        }
    }

    /// 发一条系统提醒（不走发件箱），比如「仍在后台运行」
    pub fn system_alert(&self, title: String, body: String) {
        let inner = self.lock();
        let alert = Alert::system(AlertKind::LoginRestored, title, body);
        let _ = HostNotifier(inner.host.clone()).send(&alert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct FakeHost {
        notes: Mutex<Vec<AlertInfo>>,
    }
    impl Host for FakeHost {
        fn notify(&self, alert: AlertInfo) -> bool {
            self.notes.lock().unwrap().push(alert);
            true
        }
    }

    #[test]
    fn settings_roundtrip_and_validate() {
        let defaults = default_settings();
        assert_eq!(defaults.interval_minutes, 3);
        assert!(validate_settings(defaults.clone()).is_empty());
        let mut bad = defaults.clone();
        bad.interval_minutes = 0;
        bad.meituan_on = false;
        bad.dianping_on = false;
        assert!(validate_settings(bad).len() >= 2);
        let mut settings = defaults;
        settings.dianping_max_star = 2.3; // 按 0.5 取整
        assert_eq!(
            apply_settings(&Config::default(), &settings)
                .rules
                .dianping_max_star,
            2.5
        );
    }

    #[test]
    fn launch_parsing() {
        let launch = parse_launch("review-monitor://open?review=dp:3550718756".into()).unwrap();
        assert_eq!(
            (launch.kind.as_str(), launch.review_key.as_str()),
            ("review", "dp:3550718756")
        );
        assert_eq!(
            parse_launch("review-monitor://open?page=backend".into())
                .unwrap()
                .kind,
            "backend"
        );
        assert!(parse_launch("https://x".into()).is_none());
        assert_eq!(launch_for_review("mt:1".into()).unwrap().kind, "review");
    }

    #[test]
    fn engine_drives_host() {
        let directory = tempfile::tempdir().unwrap();
        let host = Arc::new(FakeHost::default());
        let engine = Engine::new(directory.path().display().to_string(), host.clone()).unwrap();
        // 还没登录过：直接进「需要登录」，不发请求、不提醒
        assert!(!engine.has_credentials());
        engine.check_now();
        engine.tick();
        assert_eq!(engine.status().login, 2);
        assert!(engine.take_attention());
        assert!(host.notes.lock().unwrap().is_empty());
        assert!(!engine.set_credentials(" ".into(), "UA".into()));
        // 评价页：没登录时直接报错，不发请求
        let query = ReviewQuery {
            is_mt: true,
            page: 1,
            filters: HashMap::new(),
            stars: vec![1],
        };
        assert!(
            engine
                .fetch_reviews(query)
                .unwrap_err()
                .to_string()
                .contains("还没登录")
        );
        // 回复：先校验内容和编号，再看登录；都不会真的发出去
        assert!(
            engine
                .reply_review("dp:1".into(), "  ".into())
                .unwrap_err()
                .to_string()
                .contains("不能为空")
        );
        assert!(
            engine
                .reply_review("xx".into(), "谢谢".into())
                .unwrap_err()
                .to_string()
                .contains("编号")
        );
        assert!(
            engine
                .reply_review("dp:1".into(), "谢谢".into())
                .unwrap_err()
                .to_string()
                .contains("还没登录")
        );
        assert_eq!(review_filters(false).len(), 5);
        assert_eq!(review_filters(true)[0].default_value, "未回复");
        // 交来 cookie 后存进库，重开 Engine 还在；退出登录就清掉
        assert!(engine.set_credentials("bsid=1; a=2".into(), "UA".into()));
        assert!(engine.has_credentials());
        drop(engine);
        let engine = Engine::new(directory.path().display().to_string(), host).unwrap();
        assert!(engine.has_credentials());
        engine.logout();
        assert!(!engine.has_credentials());
        assert!(engine.reviews(true, 10).is_empty());
        // 保存非法设置被拒
        let mut settings = engine.settings();
        settings.interval_minutes = 999;
        assert!(!engine.save_settings(settings).is_empty());
        assert!(directory.path().join("data.db").exists());
    }

    use std::thread;

    struct PanicHost;
    impl Host for PanicHost {
        fn notify(&self, _alert: AlertInfo) -> bool {
            panic!("宿主出错")
        }
    }

    #[test]
    fn panic_while_locked_rebuilds_from_disk() {
        // 某次调用持锁时 panic 了：内存里的状态可能只改了一半，丢掉它，从磁盘重建
        let directory = tempfile::tempdir().unwrap();
        let engine =
            Engine::new(directory.path().display().to_string(), Arc::new(PanicHost)).unwrap();
        assert!(engine.set_credentials("bsid=1".into(), "UA".into()));
        assert!(engine.take_list_dirty());
        assert!(!engine.take_list_dirty(), "取过一次就清掉了（只在内存里）");
        let engine_clone = engine.clone();
        assert!(
            thread::spawn(move || engine_clone.system_alert("t".into(), "b".into()))
                .join()
                .is_err(),
            "通知时 panic"
        );
        assert!(engine.has_credentials(), "存在磁盘上的照样在");
        assert!(
            engine.take_list_dirty(),
            "内存状态是重建的：界面会整体刷新一次"
        );
    }

    #[test]
    fn alert_info_has_launch_uri() {
        let mut alert = Alert::system(AlertKind::NewBadReview, "t", "b");
        alert.review_key = Some("dp:7".into());
        let info: AlertInfo = (&alert).into();
        assert_eq!(info.launch_uri, "review-monitor://open?review=dp:7");
        assert_eq!(info.kind, "new_bad_review");
        let lost: AlertInfo = (&Alert::system(AlertKind::LoginLost, "t", "b")).into();
        assert_eq!(lost.launch_uri, "review-monitor://open?page=backend");
    }
}
