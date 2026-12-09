// release 版不弹控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activation;
mod channels;
mod harvest;
mod paths;
mod tray;
mod webview;

use chrono::Local;
use paths::Paths;
use rm_adapters::meituan::MeituanClient;
use rm_adapters::{
    SecretSealing, SqliteReviewStore, SqliteSecretStore, TomlConfigStore, WeComNotifier,
    WindowsToastNotifier, windows_toast_notifier,
};
use rm_core::activation::Activation;
use rm_core::config::{Config, LoadedConfig, WeComConfig};
use rm_core::config_store::ConfigStore;
use rm_core::monitoring::{Credentials, Login, Poller, ReviewFilter, SecretStore};
use rm_core::notify::{Alert, AlertKind, InvalidWebhookUrl, MessageTemplate, Notifier, WebhookUrl};
use rm_core::reviews::fmt_star;
use rm_core::{Platform, ReviewKey, diagnostics};
use slint::{ComponentHandle, Model, ModelRc, PhysicalSize, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use std::{env, io, ptr, thread};
use tracing_appender::{non_blocking, rolling};
use ui::{AppWindow, ReviewRow};
use webview::{Host, Inbox, PageMessage};

/// Slint 由 ui/*.slint 生成的界面代码
mod ui {
    #![expect(
        clippy::absolute_paths,
        clippy::unwrap_used,
        clippy::todo,
        reason = "slint-build 生成的代码，不归本项目改"
    )]
    slint::include_modules!();
}

const TAB_BACKEND: i32 = 1;
const LIST_LIMIT: u32 = 300;
/// 定位评价时，页面没准备好最多重试几次
const REVEAL_TRIES: u8 = 3;
/// 需要登录时，隔多久看一眼网页里有没有登录好
const HARVEST_EVERY: Duration = Duration::from_secs(3);

/// 正在后台页里定位的一条评价
struct RevealJob {
    key: ReviewKey,
    tries: u8,
    /// 已经发给页面、等回执
    sent: bool,
    /// 页面在重新载入，等它载完再发
    waiting_navigation: bool,
}

/// 把主窗口拿出来时要不要抢前台
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Raise {
    /// 用户主动操作（托盘、通知、卡片）：提到最前
    ToFront,
    /// 程序自己要人注意（掉线）：不抢前台
    Quietly,
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn main() {
    if let Err(e) = run() {
        tracing::error!("致命错误: {e:#}");
        message_box(&format!("差评监控启动失败：\n{e:#}"));
    }
}

fn run() -> anyhow::Result<()> {
    let paths = Paths::try_new()?;
    let _log_guard = init_logging(&paths.logs);
    tracing::info!("启动，数据目录 {}", paths.root.display());

    // 命令行里可能带着点通知传来的 review-monitor:// 链接
    let initial: Option<Activation> = env::args().skip(1).find_map(|arg| arg.parse().ok());
    let Some(_instance) = single_instance() else {
        // 已经有一个在跑：把请求交给它（没带链接就是让它把窗口提到前面）
        activation::forward(&paths.root, &initial.unwrap_or(Activation::Open).uri());
        return Ok(());
    };
    activation::clear(&paths.root);
    if activation::register(&paths.root)
        && windows_toast_notifier::app_id_enabled(activation::APP_ID)
    {
        windows_toast_notifier::set_app_id(activation::APP_ID);
        tracing::info!("通知使用自己的应用 ID {}", activation::APP_ID);
    } else {
        tracing::warn!("通知改用 PowerShell 的应用 ID");
    }

    let config_store = TomlConfigStore::new(paths.config.clone());
    let LoadedConfig {
        config,
        warning: config_warning,
    } = config_store.load();
    if let Some(warning) = &config_warning {
        tracing::warn!("{warning}");
    }
    let store = Box::new(SqliteReviewStore::open(&paths.db)?);
    // 和评价存储共用 data.db，在它建好库文件之后再开
    let secrets = Box::new(SqliteSecretStore::open(&paths.db, SecretSealing::Dpapi)?);
    // 设置页另开一个连接存取机器人地址（Poller 手里那个管登录凭据），同一个库
    let settings_secrets = RefCell::new(SqliteSecretStore::open(&paths.db, SecretSealing::Dpapi)?);
    let saved_webhook: Option<WebhookUrl> = settings_secrets
        .borrow()
        .load_wecom_webhook()
        .unwrap_or_else(|e| {
            tracing::warn!("读企业微信机器人地址失败: {}", diagnostics::error_chain(&e));
            None
        });
    // 保存设置、发测试消息都要用
    let saved_webhook = Rc::new(RefCell::new(saved_webhook));
    let dispatcher = channels::build_dispatcher(&config, saved_webhook.borrow().as_ref());
    let poller = Rc::new(RefCell::new(Poller::new(
        config.clone(),
        store,
        secrets,
        dispatcher,
        Instant::now(),
    )));

    let ui = AppWindow::new()?;
    settings_to_ui(&ui, &config);
    ui.set_s_wecom_webhook_hint(webhook_hint(saved_webhook.borrow().as_ref()).into());
    let banner = Rc::new(RefCell::new(config_warning.unwrap_or_default()));

    let rows: Rc<VecModel<ReviewRow>> = Rc::new(VecModel::default());
    ui.set_rows(ModelRc::from(rows.clone()));

    ui.show()?;

    let inbox: Inbox = Rc::default();
    let host: Rc<RefCell<Option<Host>>> = Rc::default();
    let window_shown = Rc::new(Cell::new(true));
    let pending: Rc<RefCell<Option<Activation>>> = Rc::new(RefCell::new(initial));
    let reveal: Rc<RefCell<Option<RevealJob>>> = Rc::default();

    // 主窗口真正创建出来以后再嵌 WebView
    {
        let weak_ui = ui.as_weak();
        let host = host.clone();
        let inbox = inbox.clone();
        let webview_directory = paths.webview.clone();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let ui = weak_ui.unwrap();
            match Host::try_new(ui.window(), &webview_directory, inbox) {
                Ok(created) => {
                    tracing::info!("WebView 已创建");
                    *host.borrow_mut() = Some(created);
                }
                Err(e) => {
                    tracing::error!("WebView 创建失败: {e:#}");
                    ui.set_banner(format!("后台页面创建失败：{e}。请确认系统已安装 Microsoft Edge WebView2 运行时。").into());
                }
            }
        });
    }

    // 后台页可见性：只在「后台页面」标签且窗口可见时显示
    let sync_backend = {
        let weak_ui = ui.as_weak();
        let host = host.clone();
        let window_shown = window_shown.clone();
        move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            if let Some(host) = host.borrow().as_ref() {
                let visible = ui.get_tab() == TAB_BACKEND && window_shown.get();
                host.user_visible.set(visible);
                if visible {
                    host.show();
                } else {
                    host.hide();
                }
            }
        }
    };

    let show_window = {
        let weak_ui = ui.as_weak();
        let window_shown = window_shown.clone();
        let sync = sync_backend.clone();
        move |raise: Raise| {
            let Some(ui) = weak_ui.upgrade() else { return };
            let _ = ui.show();
            ui.window().set_minimized(false);
            if raise == Raise::ToFront {
                activation::bring_to_front(ui.window());
            }
            window_shown.set(true);
            sync();
        }
    };

    // 关窗 = 缩到托盘（第一次提示一下）
    {
        let sync = sync_backend.clone();
        let told = Cell::new(false);
        ui.window().on_close_requested(move || {
            window_shown.set(false);
            sync();
            if !told.replace(true) {
                let alert = Alert::system(
                    AlertKind::LoginRestored,
                    "差评监控仍在后台运行",
                    "关闭窗口不会停止监控。要退出请右键托盘图标 → 退出。",
                );
                if let Err(e) = WindowsToastNotifier::default().send(&alert) {
                    tracing::warn!("「仍在后台运行」的提示没有弹出: {e}");
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    // ---- 界面回调 ----
    {
        let poller = poller.clone();
        ui.on_check_now(move || poller.borrow_mut().check_now(Instant::now()));
    }
    {
        let sync = sync_backend.clone();
        let weak_ui = ui.as_weak();
        ui.on_tab_changed(move |_| {
            if let Some(ui) = weak_ui.upgrade() {
                ui.set_backend_hint("".into());
            }
            sync();
        });
    }
    {
        let poller = poller.clone();
        ui.on_filter_changed(move |_| poller.borrow_mut().list_dirty = true);
    }
    {
        let poller = poller.clone();
        ui.on_mark_all_read(move || {
            let mut poller = poller.borrow_mut();
            let _ = poller.store.mark_all_read();
            poller.list_dirty = true;
        });
    }
    {
        // 卡片上的「标为已读 / 未读」：只改状态，不跳转
        let poller = poller.clone();
        ui.on_mark_read(move |key| {
            let mut poller = poller.borrow_mut();
            if let Err(e) = poller.store.mark_read(&key) {
                tracing::warn!("标为已读失败 {key}: {}", diagnostics::error_chain(&e));
            }
            poller.list_dirty = true;
        });
    }
    {
        let poller = poller.clone();
        ui.on_mark_unread(move |key| {
            let mut poller = poller.borrow_mut();
            if let Err(e) = poller.store.mark_unread(&key) {
                tracing::warn!("标为未读失败 {key}: {}", diagnostics::error_chain(&e));
            }
            poller.list_dirty = true;
        });
    }
    {
        // 点卡片和点通知走同一条路：切到后台页并定位这条评价
        let pending = pending.clone();
        ui.on_open_review(move |key| {
            let review_key: Result<ReviewKey, _> = key.parse();
            let target = review_key.map_or(Activation::Backend, Activation::Review);
            *pending.borrow_mut() = Some(target);
        });
    }
    {
        let host = host.clone();
        ui.on_reload_backend(move || {
            if let Some(host) = host.borrow().as_ref() {
                host.goto(webview::START_URL);
            }
        });
    }
    {
        let poller = poller.clone();
        let weak_ui = ui.as_weak();
        let banner = banner.clone();
        let saved_webhook = saved_webhook.clone();
        // 启动时读过配置以后只有这里还要用 config_store、settings_secrets，直接移进来
        ui.on_save_settings(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let config = settings_from_ui(&ui, poller.borrow().config());
            let outcome = save_settings(
                &config,
                &ui.get_s_wecom_webhook(),
                &config_store,
                &mut *settings_secrets.borrow_mut(),
                saved_webhook.borrow().as_ref(),
            );
            match outcome {
                Ok(webhook) => {
                    let dispatcher = channels::build_dispatcher(&config, webhook.as_ref());
                    poller
                        .borrow_mut()
                        .set_config(config, dispatcher, Instant::now());
                    ui.set_s_wecom_webhook("".into());
                    ui.set_s_wecom_webhook_hint(webhook_hint(webhook.as_ref()).into());
                    *saved_webhook.borrow_mut() = webhook;
                    banner.borrow_mut().clear();
                    ui.set_settings_ok(true);
                    ui.set_settings_msg(
                        format!("已保存 {}", Local::now().format("%H:%M:%S")).into(),
                    );
                    tracing::info!("设置已保存");
                }
                Err(why) => {
                    ui.set_settings_ok(false);
                    ui.set_settings_msg(format!("没有保存：{why}").into());
                }
            }
        });
    }
    {
        let weak_ui = ui.as_weak();
        ui.on_test_wecom(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            let wecom = wecom_from_ui(&ui);
            let checked = test_webhook(&ui.get_s_wecom_webhook(), saved_webhook.borrow().as_ref())
                .and_then(|webhook| {
                    wecom
                        .validate()
                        .map(|()| webhook)
                        .map_err(|problems| problems.join("；"))
                });
            let webhook = match checked {
                Ok(webhook) => webhook,
                Err(why) => {
                    ui.set_wecom_test_ok(false);
                    ui.set_wecom_test_message(why.into());
                    return;
                }
            };
            // 上面校验过，解析不了只会是程序写错
            let template: MessageTemplate = wecom.template.parse().unwrap_or_default();
            ui.set_wecom_testing(true);
            ui.set_wecom_test_ok(true);
            ui.set_wecom_test_message("正在发送…".into());
            let weak_ui = ui.as_weak();
            // 网络不好时要等好几秒：在后台线程发，界面不卡。测试消息不进发件箱
            thread::spawn(move || {
                let notifier = WeComNotifier::new(&webhook, wecom.mention_mobiles, template);
                let outcome = notifier.send(&Alert::test_message(Local::now()));
                let shown = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak_ui.upgrade() else { return };
                    match outcome {
                        Ok(()) => {
                            ui.set_wecom_test_ok(true);
                            ui.set_wecom_test_message("测试消息已发出，请到群里查看".into());
                        }
                        Err(e) => {
                            ui.set_wecom_test_ok(false);
                            ui.set_wecom_test_message(format!("测试失败：{e}").into());
                        }
                    }
                    ui.set_wecom_testing(false);
                });
                if let Err(e) = shown {
                    tracing::warn!("测试结果没能显示到界面: {e}");
                }
            });
        });
    }
    {
        let weak_ui = ui.as_weak();
        ui.on_reset_settings(move || {
            let Some(ui) = weak_ui.upgrade() else { return };
            settings_to_ui(&ui, &Config::default());
            ui.set_settings_ok(true);
            ui.set_settings_msg("已填入默认值，点「保存」后生效".into());
        });
    }

    let tray = match tray::Tray::try_new() {
        Ok(tray) => Some(tray),
        Err(e) => {
            tracing::error!("托盘图标创建失败: {e:#}");
            None
        }
    };

    // ---- 主循环：每 250ms 驱动一次 ----
    let main_timer = slint::Timer::default();
    {
        let weak_ui = ui.as_weak();
        let show = show_window;
        let sync = sync_backend;
        let root = paths.root;
        let source = MeituanClient::default();
        let harvest = RefCell::new(harvest::Harvest::default());
        let harvest_at: Cell<Option<Instant>> = Cell::new(None);
        let web_user_agent = RefCell::new(String::new());
        let on_backend = Cell::new(false);
        let last_size: Cell<Option<PhysicalSize>> = Cell::new(None);
        let last_tooltip = RefCell::new(String::new());
        main_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                for action in tray::Tray::poll() {
                    match action {
                        tray::TrayAction::Open => show(Raise::ToFront),
                        tray::TrayAction::CheckNow => {
                            poller.borrow_mut().check_now(Instant::now());
                        }
                        tray::TrayAction::Quit => {
                            tracing::info!("从托盘退出");
                            let _ = slint::quit_event_loop();
                            return;
                        }
                    }
                }
                // 点通知 / 卡片 / 再次双击 exe 传来的跳转请求
                if let Some(uri) = activation::take(&root) {
                    tracing::info!("收到跳转请求: {uri}");
                    if let Ok(target) = uri.parse() {
                        *pending.borrow_mut() = Some(target);
                    }
                }
                let target = pending.borrow_mut().take();
                if let Some(target) = target {
                    match target {
                        Activation::Open => show(Raise::ToFront),
                        Activation::Backend => {
                            ui.set_tab(TAB_BACKEND);
                            show(Raise::ToFront);
                        }
                        Activation::Review(key) => {
                            {
                                let mut poller = poller.borrow_mut();
                                let _ = poller.store.mark_read(&key.to_string());
                                poller.list_dirty = true;
                            }
                            ui.set_tab(TAB_BACKEND);
                            ui.set_backend_hint("正在定位这条评价…".into());
                            show(Raise::ToFront);
                            *reveal.borrow_mut() = Some(RevealJob {
                                key,
                                tries: 0,
                                sent: false,
                                waiting_navigation: false,
                            });
                        }
                    }
                }

                let host_slot = host.borrow();
                let Some(host) = host_slot.as_ref() else {
                    return;
                };
                if let Some(job) = reveal.borrow_mut().as_mut()
                    && !job.sent
                    && !job.waiting_navigation
                {
                    host.reveal(job.key);
                    job.sent = true;
                }
                // 跟随窗口尺寸
                let size = ui.window().size();
                if last_size.get() != Some(size) {
                    last_size.set(Some(size));
                    host.layout(ui.window());
                }
                host.pump();

                let messages: Vec<PageMessage> = inbox.borrow_mut().drain(..).collect();
                let now = Instant::now();
                let mut entered = false;
                for message in &messages {
                    if message.kind == "reveal" {
                        on_reveal_result(&ui, host, &mut reveal.borrow_mut(), message);
                        continue;
                    }
                    if message.kind != "nav" {
                        continue;
                    }
                    on_backend.set(message.is_backend_navigation());
                    entered |= message.is_backend_navigation();
                    if let Some(user_agent) = &message.user_agent {
                        *web_user_agent.borrow_mut() = user_agent.clone();
                    }
                    if message.is_backend_navigation()
                        && message.on_reviews()
                        && let Some(job) = reveal.borrow_mut().as_mut()
                    {
                        job.waiting_navigation = false; // 评价页载完了，下一拍重发
                    }
                }

                // 网页里登录好了就把 cookie 交给 Poller（读 cookie 时别借着 poller：它会转一圈消息循环）
                let login = poller.borrow().status.login;
                let due = harvest_at.get().is_none_or(|at| {
                    login == Login::Out && now.duration_since(at) >= HARVEST_EVERY
                });
                if entered || due {
                    harvest_at.set(Some(now));
                    if let Some(header) = host.cookie_header() {
                        let web = Credentials::from_header(&header, &web_user_agent.borrow());
                        let trigger = if entered {
                            harvest::Trigger::EnteredBackend
                        } else {
                            harvest::Trigger::Timer
                        };
                        let hand = harvest.borrow_mut().should_hand(
                            &web,
                            poller.borrow().credentials(),
                            login,
                            trigger,
                        );
                        if hand {
                            poller
                                .borrow_mut()
                                .set_credentials(&header, &web.user_agent, now);
                        }
                    }
                }

                let mut poller_ref = poller.borrow_mut();
                poller_ref.pump(&source, now, now_ms());

                if poller_ref.attention {
                    poller_ref.attention = false;
                    // 网页还停在掉线前的页面：重新载入，没登录会自动跳到登录页。用户正看着就别动它
                    if on_backend.get() && !host.user_visible.get() {
                        host.goto(webview::START_URL);
                    }
                    drop(poller_ref);
                    drop(host_slot);
                    ui.set_tab(TAB_BACKEND);
                    show(Raise::Quietly);
                    sync();
                    poller_ref = poller.borrow_mut();
                }
                update_status(&ui, &poller_ref, &banner.borrow());
                if poller_ref.list_dirty {
                    poller_ref.list_dirty = false;
                    refresh_rows(&ui, &poller_ref, &rows);
                }
                if let Some(tray) = &tray {
                    let tooltip = format!("差评监控 · {}", poller_ref.status.message);
                    if *last_tooltip.borrow() != tooltip {
                        tray.set_tooltip(&tooltip);
                        *last_tooltip.borrow_mut() = tooltip;
                    }
                }
            },
        );
    }

    slint::run_event_loop_until_quit()?;
    tracing::info!("退出");
    Ok(())
}

/// 页面回传的定位结果
fn on_reveal_result(
    ui: &AppWindow,
    host: &Host,
    job_slot: &mut Option<RevealJob>,
    message: &PageMessage,
) {
    let Some(job) = job_slot.as_mut() else { return };
    let error = message.error.as_deref();
    tracing::info!("定位评价 {} 结果: {}", job.key, error.unwrap_or("ok"));
    match error {
        None => {
            ui.set_backend_hint("".into());
            *job_slot = None;
        }
        // 页面还没加载好 / 不在评价页：载入评价页，载完再试
        Some("no_rm" | "no_iframe") if job.tries + 1 < REVEAL_TRIES => {
            job.tries += 1;
            job.sent = false;
            job.waiting_navigation = true;
            if !(error == Some("no_rm") && message.on_reviews()) {
                host.goto(webview::START_URL);
            }
        }
        Some("not_found") => {
            ui.set_backend_hint(
                "当前列表里没找到这条评价（可能被筛选条件挡住，或不在第一页），请在下面手动翻找"
                    .into(),
            );
            *job_slot = None;
        }
        Some(_) => {
            ui.set_backend_hint("没能自动定位到这条评价，请在下面手动查找".into());
            *job_slot = None;
        }
    }
}

fn update_status(ui: &AppWindow, poller: &Poller, banner: &str) {
    let status = &poller.status;
    ui.set_logged_in(match status.login {
        Login::Unknown => 0,
        Login::In => 1,
        Login::Out => 2,
    });
    ui.set_busy(status.busy);
    ui.set_status_text(status.message.clone().into());
    let next = match (status.busy, status.next_at, status.login) {
        (true, _, _) => String::new(),
        (_, _, Login::Out) => "监控已暂停，登录后自动恢复".into(),
        (_, Some(at), _) => {
            let left = at.saturating_duration_since(Instant::now()).as_secs();
            if left >= 60 {
                format!("{} 分 {} 秒后再次检查", left / 60, left % 60)
            } else {
                format!("{left} 秒后再次检查")
            }
        }
        _ => String::new(),
    };
    let last = status
        .last_ok
        .map(|at| format!("上次成功 {}", at.format("%m-%d %H:%M")))
        .unwrap_or_default();
    let separator = if last.is_empty() || next.is_empty() {
        ""
    } else {
        " · "
    };
    ui.set_next_text(format!("{last}{separator}{next}").into());
    let mut text = banner.to_string();
    if let Ok(count) = poller.store.gave_up_count()
        && count > 0
    {
        if !text.is_empty() {
            text.push_str("  ");
        }
        let _ = write!(text, "有 {count} 条通知多次发送失败已放弃，详见日志。");
    }
    ui.set_banner(text.into());
}

fn refresh_rows(ui: &AppWindow, poller: &Poller, rows: &VecModel<ReviewRow>) {
    let only_bad = ui.get_only_bad();
    let filter = if only_bad {
        ReviewFilter::BadOnly
    } else {
        ReviewFilter::All
    };
    let list = poller.store.recent(LIST_LIMIT, filter).unwrap_or_default();
    let new_rows: Vec<ReviewRow> = list
        .iter()
        .map(|stored| {
            let review = &stored.review;
            ReviewRow {
                key: review.key.clone().into(),
                platform: review.platform.label().into(),
                is_mt: review.platform == Platform::Meituan,
                star: format!("{}★", fmt_star(review.star)).into(),
                star_value: review.star,
                time: review.add_time.format("%m-%d %H:%M").to_string().into(),
                content: review.content.clone().into(),
                source: review.source.clone().into(),
                replied: review.replied,
                bad: stored.is_bad,
                read: stored.read,
            }
        })
        .collect();
    rows.set_vec(new_rows);
    let unread = poller.store.unread_bad_count().unwrap_or(0);
    ui.set_unread(unread as i32);
    let bad_total = list.iter().filter(|stored| stored.is_bad).count();
    ui.set_list_summary(SharedString::from(if only_bad {
        format!("共 {bad_total} 条差评，未读 {unread} 条")
    } else {
        format!(
            "最近 {} 条评价（其中差评 {bad_total} 条）",
            rows.row_count()
        )
    }));
}

fn settings_to_ui(ui: &AppWindow, config: &Config) {
    ui.set_s_interval(config.poll.interval_minutes as f32);
    ui.set_s_jitter(config.poll.jitter_percent as f32);
    ui.set_s_overlap(config.poll.overlap_minutes as f32);
    ui.set_s_lookback(config.poll.first_run_lookback_hours as f32);
    ui.set_s_max_pages(config.poll.max_pages as f32);
    ui.set_s_mt_star(config.rules.meituan_max_star);
    ui.set_s_dp_star(config.rules.dianping_max_star);
    ui.set_s_mt_on(config.rules.platforms.contains(&Platform::Meituan));
    ui.set_s_dp_on(config.rules.platforms.contains(&Platform::Dianping));
    ui.set_s_only_unreplied(config.rules.only_unreplied);
    ui.set_s_alert_existing(config.rules.alert_existing_on_first_run);
    ui.set_s_toast_on(config.notify.enabled.iter().any(|n| n == "toast"));
    let wecom = &config.notify.wecom;
    ui.set_s_wecom_on(wecom.enabled);
    ui.set_s_wecom_webhook("".into());
    ui.set_s_wecom_mobiles(wecom.mention_mobiles.join("\n").into());
    ui.set_s_wecom_template(wecom.template.clone().into());
}

/// 设置页「企业微信群」一节的开关、手机号、模板（机器人地址另外处理）
fn wecom_from_ui(ui: &AppWindow) -> WeComConfig {
    let mobiles = ui.get_s_wecom_mobiles();
    WeComConfig {
        enabled: ui.get_s_wecom_on(),
        // 一行一个，去掉首尾空白和空行
        mention_mobiles: mobiles
            .lines()
            .map(str::trim)
            .filter(|mobile| !mobile.is_empty())
            .map(String::from)
            .collect(),
        template: ui.get_s_wecom_template().to_string(),
    }
}

/// 机器人地址输入框的占位文字
fn webhook_hint(webhook: Option<&WebhookUrl>) -> String {
    match webhook {
        Some(webhook) => format!("已设置（{}）", webhook.masked()),
        None => "未设置".into(),
    }
}

/// 发测试消息用哪个地址：输入框里新粘贴的，没有就用已保存的
fn test_webhook(typed: &str, saved: Option<&WebhookUrl>) -> Result<WebhookUrl, String> {
    if typed.trim().is_empty() {
        return saved
            .cloned()
            .ok_or_else(|| "请先填写机器人地址".to_string());
    }
    let parsed: Result<WebhookUrl, InvalidWebhookUrl> = typed.parse();
    parsed.map_err(|e| e.to_string())
}

/// 保存设置：校验 → 存新粘贴的机器人地址 → 存配置文件。
/// 返回之后要用的机器人地址（新粘贴的或已保存的）；没保存时返回给人看的原因
fn save_settings(
    config: &Config,
    typed_webhook: &str,
    config_store: &dyn ConfigStore,
    secrets: &mut dyn SecretStore,
    saved_webhook: Option<&WebhookUrl>,
) -> Result<Option<WebhookUrl>, String> {
    let new_webhook: Option<WebhookUrl> = if typed_webhook.trim().is_empty() {
        None
    } else {
        let parsed: Result<WebhookUrl, InvalidWebhookUrl> = typed_webhook.parse();
        Some(parsed.map_err(|e| e.to_string())?)
    };
    let webhook = new_webhook.clone().or_else(|| saved_webhook.cloned());
    if config.notify.wecom.enabled && webhook.is_none() {
        return Err("开启企业微信群提醒前，请先填写机器人地址".into());
    }
    // 先校验整份配置，免得地址存了、配置却没存上
    config.validate().map_err(|problems| problems.join("；"))?;
    if let Some(new_webhook) = &new_webhook {
        secrets.save_wecom_webhook(new_webhook).map_err(|e| {
            tracing::warn!("保存机器人地址失败: {}", diagnostics::error_chain(&e));
            e.to_string()
        })?;
    }
    config_store.save(config).map_err(|e| e.to_string())?;
    Ok(webhook)
}

fn settings_from_ui(ui: &AppWindow, base: &Config) -> Config {
    let mut config = base.clone();
    config.poll.interval_minutes = ui.get_s_interval().round() as u32;
    config.poll.jitter_percent = ui.get_s_jitter().round() as u32;
    config.poll.overlap_minutes = ui.get_s_overlap().round() as u32;
    config.poll.first_run_lookback_hours = ui.get_s_lookback().round() as u32;
    config.poll.max_pages = ui.get_s_max_pages().round() as u32;
    config.rules.meituan_max_star = (ui.get_s_mt_star() * 2.0).round() / 2.0;
    config.rules.dianping_max_star = (ui.get_s_dp_star() * 2.0).round() / 2.0;
    config.rules.platforms = Platform::ALL
        .into_iter()
        .filter(|platform| match platform {
            Platform::Meituan => ui.get_s_mt_on(),
            Platform::Dianping => ui.get_s_dp_on(),
        })
        .collect();
    config.rules.only_unreplied = ui.get_s_only_unreplied();
    config.rules.alert_existing_on_first_run = ui.get_s_alert_existing();
    config.notify.enabled.retain(|n| n != "toast");
    if ui.get_s_toast_on() {
        config.notify.enabled.insert(0, "toast".into());
    }
    config.notify.wecom = wecom_from_ui(ui);
    config
}

fn init_logging(directory: &Path) -> Option<non_blocking::WorkerGuard> {
    use tracing_subscriber::prelude::*;
    use tracing_subscriber::{EnvFilter, fmt};
    let appender = rolling::Builder::new()
        .rotation(rolling::Rotation::DAILY)
        .filename_prefix("review-monitor")
        .filename_suffix("log")
        .max_log_files(14)
        .build(directory)
        .ok()?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("RM_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,review_monitor=debug,rm_core=debug"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(writer).with_ansi(false))
        .with(fmt::layer().with_writer(io::stderr))
        .init();
    Some(guard)
}

/// 全局命名互斥量：同一时间只允许一个实例（避免两份程序同时用一个登录态轮询）
#[expect(unsafe_code, reason = "命名互斥量要调 Win32 API")]
fn single_instance() -> Option<isize> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "Local\\review-monitor-single-instance\0"
        .encode_utf16()
        .collect();
    // SAFETY: name 是以 0 结尾的 UTF-16，调用期间活着；安全属性传空指针表示默认
    let handle = unsafe { CreateMutexW(ptr::null(), 1, name.as_ptr()) };
    if handle.is_null() {
        return Some(0);
    }
    // SAFETY: 只读当前线程的错误码
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return None;
    }
    Some(handle as isize)
}

#[expect(unsafe_code, reason = "启动失败时弹系统对话框要调 Win32 API")]
fn message_box(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let text_wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let caption_wide: Vec<u16> = "差评监控".encode_utf16().chain([0]).collect();
    // SAFETY: 两个都是以 0 结尾的 UTF-16，调用期间活着；没有父窗口传空指针
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            text_wide.as_ptr(),
            caption_wide.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        )
    };
}
