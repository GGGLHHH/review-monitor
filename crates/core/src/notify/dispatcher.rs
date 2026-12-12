//! 把提醒分发给启用的渠道：新差评、系统消息都走发件箱（失败了按 1 / 5 / 15 / 15 分钟重试）。
//!
//! 发一轮分三步：[`Dispatcher::plan`] 从发件箱取出到期的项，[`Delivery::run`] 发出去，
//! [`DeliveryResults::apply`] 把结果记回发件箱。取和记只碰数据库，很快；发要联网，一批可能要好几秒，
//! 宿主可以把它放到别的线程上跑（见 [`DeliveryRunner`]），界面就不会卡。
//!
//! 渠道连不上（[`NotifyError::Unreachable`]：断网、超时、对方临时出错）时，同一批里这个渠道剩下的项都先不发，
//! 也不记失败次数，留到下一轮：每条都等一次超时太慢，断网也不该把重试次数耗光。
//! 渠道配置不对（[`NotifyError::Misconfigured`]）也一样暂停、不记次数，另外把原因交给宿主显示
//! （[`DeliveryResults::channel_health`]），修好后积压的自动补发。
use super::alert::Alert;
use super::notifier::{Notifier, NotifyError};
use crate::diagnostics;
use crate::monitoring::{OutboxState, ReviewStore, StoreError};
use std::sync::Arc;

/// 系统消息入队后超过这么久（毫秒）还没发出去就过期不发：掉线、恢复这类状态早已过时，发出去只会误导人
const SYSTEM_ALERT_MAX_AGE_MS: i64 = 30 * 60_000;

pub struct Dispatcher {
    notifiers: Vec<Arc<dyn Notifier>>,
}

/// 一批发完记下来的结果。连不上、留到下一轮的项两边都不算
#[derive(Debug, Default, PartialEq)]
pub struct FlushReport {
    pub sent: u32,
    pub failed: u32,
}

/// 一批要发的提醒：从发件箱里取出来、还没发。不碰数据库，可以交给别的线程去发
#[must_use]
pub struct Delivery {
    items: Vec<Item>,
}

struct Item {
    target: Target,
    /// 打日志用：评价 key；系统消息是「系统消息」
    label: String,
    notifier: Arc<dyn Notifier>,
    alert: Alert,
}

/// 发件箱里的哪一项（两个发件箱各自的 id）
#[derive(Debug, Clone, Copy)]
enum Target {
    Review(i64),
    System(i64),
}

/// 一批发完的结果，交回来记进发件箱（[`DeliveryResults::apply`]）
#[must_use]
#[derive(Default)]
pub struct DeliveryResults {
    outcomes: Vec<Outcome>,
}

struct Outcome {
    target: Target,
    label: String,
    notifier: &'static str,
    attempt: Attempt,
}

/// 一批里已经连不上的渠道
#[derive(Default)]
struct OfflineChannels {
    ids: Vec<&'static str>,
}

impl OfflineChannels {
    fn contains(&self, id: &str) -> bool {
        self.ids.contains(&id)
    }

    fn add(&mut self, id: &'static str) {
        if !self.contains(id) {
            self.ids.push(id);
        }
    }
}

/// 发一条的结果
enum Attempt {
    Sent,
    /// 对方拒绝等：记一次失败，按重试节奏再发
    Failed(NotifyError),
    /// 渠道连不上：这一批不再试它，不记次数
    Deferred,
    /// 渠道配置不对：同上，另外记下原因给人看
    Paused(String),
}

/// 一批发完后看得出来的渠道状况
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelHealth {
    /// 配置不对，暂停了；原因给人看
    Misconfigured(String),
    /// 发出去过：之前的配置问题已经好了
    Working,
}

/// 谁来跑「发」这一步。同一时间最多一批在路上：交出一批（`submit`）以后，
/// 取回（`collect`）它的结果之前不会再交
pub trait DeliveryRunner: Send {
    fn submit(&mut self, delivery: Delivery);
    /// 交出的那批发完了就给结果；还在发返回 None
    fn collect(&mut self) -> Option<DeliveryResults>;
}

/// 就在调用的线程上发（测试、安卓用；电脑版换成后台线程）
#[derive(Default)]
pub struct InlineRunner {
    done: Option<DeliveryResults>,
}

impl DeliveryRunner for InlineRunner {
    fn submit(&mut self, delivery: Delivery) {
        self.done = Some(delivery.run());
    }

    fn collect(&mut self) -> Option<DeliveryResults> {
        self.done.take()
    }
}

impl Dispatcher {
    #[must_use]
    pub fn new(notifiers: Vec<Box<dyn Notifier>>) -> Self {
        Self {
            notifiers: notifiers.into_iter().map(Arc::from).collect(),
        }
    }

    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.notifiers.iter().map(|n| n.id()).collect()
    }

    fn notifier(&self, id: &str) -> Option<&Arc<dyn Notifier>> {
        self.notifiers.iter().find(|n| n.id() == id)
    }

    /// 系统消息（掉线、恢复、接口异常）给每个渠道入队，下一次发件时发出（Poller 当拍就发）。
    /// 入队失败的就不发了：库都写不进，别的也发不出去
    pub fn enqueue_system(&self, store: &mut dyn ReviewStore, alert: &Alert, now_ms: i64) {
        for notifier in &self.notifiers {
            if let Err(e) = store.enqueue_system(notifier.id(), alert, now_ms) {
                tracing::error!(
                    "系统消息入队失败 {}，这条不发了: {}",
                    notifier.id(),
                    diagnostics::error_chain(&e)
                );
            }
        }
    }

    /// 取出所有到期的发件项（先评价、后系统消息）。渠道已经关掉的留在发件箱，重新启用后继续发；
    /// 评价已经不在库里的记一次失败；入队太久还没发出的系统消息过期不发
    pub fn plan(&self, store: &mut dyn ReviewStore, now_ms: i64) -> Result<Delivery, StoreError> {
        let mut items = Vec::new();
        for due in store.due_outbox(now_ms)? {
            let Some(notifier) = self.notifier(&due.notifier) else {
                continue;
            };
            let Some(review) = store.get_review(&due.review_key)? else {
                store.mark_failed(due.id, now_ms, "评价不存在")?;
                continue;
            };
            items.push(Item {
                target: Target::Review(due.id),
                label: due.review_key,
                notifier: Arc::clone(notifier),
                alert: Alert::from_review(&review),
            });
        }
        let expired = store.expire_system_outbox(now_ms - SYSTEM_ALERT_MAX_AGE_MS)?;
        if expired > 0 {
            tracing::info!("{expired} 条系统消息超过 30 分钟没发出去，已过期不发");
        }
        for due in store.due_system_outbox(now_ms)? {
            let Some(notifier) = self.notifier(&due.notifier) else {
                continue;
            };
            items.push(Item {
                target: Target::System(due.id),
                label: "系统消息".into(),
                notifier: Arc::clone(notifier),
                alert: due.alert,
            });
        }
        Ok(Delivery { items })
    }

    /// 取出、发送、记结果一气呵成，就在调用的线程上发
    pub fn flush(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
    ) -> Result<FlushReport, StoreError> {
        self.plan(store, now_ms)?.run().apply(store, now_ms)
    }
}

impl Delivery {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 发出去（联网，可能要好几秒）。某个渠道失败不影响其他渠道
    pub fn run(self) -> DeliveryResults {
        let mut offline = OfflineChannels::default();
        let outcomes = self
            .items
            .into_iter()
            .map(|item| Outcome {
                target: item.target,
                notifier: item.notifier.id(),
                attempt: attempt(item.notifier.as_ref(), &item.alert, &mut offline),
                label: item.label,
            })
            .collect();
        DeliveryResults { outcomes }
    }
}

/// 发一条；渠道这一批已经连不上就不发
fn attempt(notifier: &dyn Notifier, alert: &Alert, offline: &mut OfflineChannels) -> Attempt {
    if offline.contains(notifier.id()) {
        return Attempt::Deferred;
    }
    match notifier.send(alert) {
        Ok(()) => Attempt::Sent,
        Err(NotifyError::Unreachable { reason }) => {
            tracing::warn!("{} 连不上，这一批剩下的先不发: {reason}", notifier.id());
            offline.add(notifier.id());
            Attempt::Deferred
        }
        Err(NotifyError::Misconfigured { reason }) => {
            tracing::warn!("{} 配置不对，暂停发送、修好后补发: {reason}", notifier.id());
            offline.add(notifier.id());
            Attempt::Paused(reason)
        }
        Err(e) => Attempt::Failed(e),
    }
}

impl DeliveryResults {
    /// 这一批里看得出状况的渠道：因为配置不对暂停了，或者发出去过（以最后一条为准）。
    /// 只是连不上、被拒的看不出配置好坏，不列
    #[must_use]
    pub fn channel_health(&self) -> Vec<(&'static str, ChannelHealth)> {
        let mut health: Vec<(&'static str, ChannelHealth)> = Vec::new();
        for outcome in &self.outcomes {
            let seen = match &outcome.attempt {
                Attempt::Paused(reason) => ChannelHealth::Misconfigured(reason.clone()),
                Attempt::Sent => ChannelHealth::Working,
                Attempt::Failed(_) | Attempt::Deferred => continue,
            };
            match health.iter_mut().find(|(id, _)| *id == outcome.notifier) {
                Some(entry) => entry.1 = seen,
                None => health.push((outcome.notifier, seen)),
            }
        }
        health
    }

    /// 结果记进发件箱：发出去的标已发，被拒的记一次失败（按节奏重试或放弃），连不上的原样留着。
    /// 系统消息在路上时可能已经被相反的消息顶掉、或者过期了：只改还在待发的，不把作废的又变回待发
    pub fn apply(
        self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
    ) -> Result<FlushReport, StoreError> {
        let mut report = FlushReport::default();
        for outcome in self.outcomes {
            match (outcome.target, outcome.attempt) {
                (_, Attempt::Deferred | Attempt::Paused(_)) => {}
                (Target::Review(id), Attempt::Sent) => {
                    store.mark_sent(id)?;
                    report.sent += 1;
                }
                (Target::Review(id), Attempt::Failed(e)) => {
                    tracing::warn!("推送失败 {} {}: {e}", outcome.notifier, outcome.label);
                    store.mark_failed(id, now_ms, &e.to_string())?;
                    report.failed += 1;
                }
                (Target::System(id), attempt) => {
                    if store.system_outbox_status(id)?.state != OutboxState::Pending {
                        continue;
                    }
                    if let Attempt::Failed(e) = attempt {
                        tracing::warn!("{}推送失败 {}: {e}", outcome.label, outcome.notifier);
                        store.mark_system_failed(id, now_ms, &e.to_string())?;
                        report.failed += 1;
                    } else {
                        store.mark_system_sent(id)?;
                        report.sent += 1;
                    }
                }
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::{InMemoryReviewStore, IngestMode, OutboxState};
    use crate::notify::{AlertKind, NotifyError};
    use crate::reviews::{Platform, Review, Rules};
    use chrono::{Local, TimeZone};
    use std::sync::{Arc, Mutex};

    fn review(content: &str, star: f32) -> Review {
        Review {
            key: "dp:1".into(),
            platform: Platform::Dianping,
            feedback_id: 1,
            add_time: Local.with_ymd_and_hms(2026, 11, 10, 19, 49, 0).unwrap(),
            star,
            content: content.into(),
            replied: false,
            source: String::new(),
            poi_name: String::new(),
            user_name: String::new(),
        }
    }

    /// 记下收到的标题；ok=false 时每次都被对方拒绝（记失败次数、按节奏重试）
    struct Fake {
        id: &'static str,
        ok: bool,
        got: Arc<Mutex<Vec<String>>>,
    }

    /// 总是连不上（断网、超时），记下被调用的次数
    struct Offline {
        calls: Arc<Mutex<u32>>,
    }
    impl Notifier for Offline {
        fn id(&self) -> &'static str {
            "offline"
        }
        fn send(&self, _alert: &Alert) -> Result<(), NotifyError> {
            *self.calls.lock().unwrap() += 1;
            Err(NotifyError::Unreachable {
                reason: "连不上".into(),
            })
        }
    }
    impl Notifier for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
            self.got.lock().unwrap().push(alert.title.clone());
            if self.ok {
                Ok(())
            } else {
                Err(NotifyError::Rejected {
                    reason: "down".into(),
                })
            }
        }
    }

    #[test]
    fn flush_isolates_failures() {
        let got = Arc::new(Mutex::new(vec![]));
        let dispatcher = Dispatcher::new(vec![
            Box::new(Fake {
                id: "bad",
                ok: false,
                got: got.clone(),
            }),
            Box::new(Fake {
                id: "good",
                ok: true,
                got: got.clone(),
            }),
        ]);
        let mut store = InMemoryReviewStore::default();
        let rules = Rules {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
        };
        store
            .ingest(
                &[review("难吃", 1.0)],
                &rules,
                &dispatcher.ids(),
                IngestMode::Alert,
                0,
            )
            .unwrap();
        let report = dispatcher.flush(&mut store, 0).unwrap();
        assert_eq!(report, FlushReport { sent: 1, failed: 1 });
        assert_eq!(got.lock().unwrap().len(), 2);
        let due = store.due_outbox(i64::MAX).unwrap();
        assert_eq!(due.len(), 1, "只剩失败的那条待重试");
        assert_eq!((due[0].notifier.as_str(), due[0].attempts), ("bad", 1));
    }

    #[test]
    fn system_alert_failure_is_retried_later() {
        const NOW: i64 = 1_800_000_000_000;
        let good_got = Arc::new(Mutex::new(vec![]));
        let bad_got = Arc::new(Mutex::new(vec![]));
        let dispatcher = Dispatcher::new(vec![
            Box::new(Fake {
                id: "good",
                ok: true,
                got: good_got.clone(),
            }),
            Box::new(Fake {
                id: "bad",
                ok: false,
                got: bad_got.clone(),
            }),
        ]);
        let mut store = InMemoryReviewStore::default();
        let alert = Alert::system(AlertKind::LoginLost, "需要重新登录", "请登录");
        dispatcher.enqueue_system(&mut store, &alert, NOW);
        dispatcher.flush(&mut store, NOW).unwrap();
        assert_eq!(good_got.lock().unwrap().len(), 1, "好的渠道马上收到");
        assert_eq!(bad_got.lock().unwrap().len(), 1, "坏的渠道马上试过一次");
        assert!(store.due_system_outbox(NOW).unwrap().is_empty());
        let due = store.due_system_outbox(NOW + 60_000).unwrap();
        assert_eq!(due.len(), 1, "只有坏的那条等重试");
        assert_eq!((due[0].notifier.as_str(), due[0].attempts), ("bad", 1));
        let report = dispatcher.flush(&mut store, NOW + 60_000).unwrap();
        assert_eq!(report, FlushReport { sent: 0, failed: 1 });
        assert_eq!(bad_got.lock().unwrap().len(), 2, "一分钟后重试");
        assert_eq!(good_got.lock().unwrap().len(), 1, "发过的不再发");
    }
    fn bad_rules() -> Rules {
        Rules {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
        }
    }

    /// 连不上的渠道：本轮只试第一条，剩下的（含系统消息）留到下次，次数都不记；别的渠道照常发
    #[test]
    fn unreachable_channel_is_skipped_for_rest_of_flush() {
        const NOW: i64 = 1_800_000_000_000;
        let calls = Arc::new(Mutex::new(0));
        let good_got = Arc::new(Mutex::new(vec![]));
        let dispatcher = Dispatcher::new(vec![
            Box::new(Offline {
                calls: calls.clone(),
            }),
            Box::new(Fake {
                id: "good",
                ok: true,
                got: good_got.clone(),
            }),
        ]);
        let mut store = InMemoryReviewStore::default();
        let reviews: Vec<Review> = (1..=5)
            .map(|id| Review {
                key: format!("dp:{id}"),
                feedback_id: id,
                ..review("难吃", 1.0)
            })
            .collect();
        store
            .ingest(
                &reviews,
                &bad_rules(),
                &dispatcher.ids(),
                IngestMode::Alert,
                NOW,
            )
            .unwrap();
        store
            .enqueue_system(
                "offline",
                &Alert::system(AlertKind::ApiError, "t", "b"),
                NOW,
            )
            .unwrap();
        dispatcher.flush(&mut store, NOW).unwrap();
        assert_eq!(*calls.lock().unwrap(), 1, "连不上的渠道本轮只试一次");
        assert_eq!(good_got.lock().unwrap().len(), 5, "正常渠道 5 条都发出");
        let due = store.due_outbox(NOW).unwrap();
        let offline: Vec<u32> = due
            .iter()
            .filter(|item| item.notifier == "offline")
            .map(|item| item.attempts)
            .collect();
        assert_eq!(offline, [0; 5], "5 条都还在、次数不变，下次 flush 立刻能发");
        let system = store.due_system_outbox(NOW).unwrap();
        assert_eq!(system.len(), 1, "系统消息也留到下次");
        assert_eq!(system[0].attempts, 0, "不记次数");
        dispatcher.flush(&mut store, NOW).unwrap();
        assert_eq!(*calls.lock().unwrap(), 2, "下次 flush 再试一次");
    }

    /// 入队超过 30 分钟还没发出的系统消息过期，不再发；不算放弃
    #[test]
    fn stale_system_alert_expires_instead_of_sending() {
        const NOW: i64 = 1_800_000_000_000;
        let got = Arc::new(Mutex::new(vec![]));
        let dispatcher = Dispatcher::new(vec![Box::new(Fake {
            id: "good",
            ok: true,
            got: got.clone(),
        })]);
        let mut store = InMemoryReviewStore::default();
        let stale = store
            .enqueue_system("good", &Alert::system(AlertKind::LoginLost, "旧", "b"), NOW)
            .unwrap();
        let recent = store
            .enqueue_system(
                "good",
                &Alert::system(AlertKind::ApiError, "新", "b"),
                NOW + 2 * 60_000,
            )
            .unwrap();
        let report = dispatcher.flush(&mut store, NOW + 31 * 60_000).unwrap();
        assert_eq!(report, FlushReport { sent: 1, failed: 0 });
        assert_eq!(*got.lock().unwrap(), ["新"], "过期的不发");
        let stale_state = store.system_outbox_status(stale).unwrap().state;
        assert_eq!(stale_state, OutboxState::Expired);
        let recent_state = store.system_outbox_status(recent).unwrap().state;
        assert_eq!(recent_state, OutboxState::Sent);
        assert_eq!(store.gave_up_count().unwrap(), 0, "过期不算放弃");
    }

    /// Dispatcher::system 的立即发送也一样：连不上不记次数
    #[test]
    fn system_alert_to_unreachable_channel_keeps_attempts() {
        const NOW: i64 = 1_800_000_000_000;
        let calls = Arc::new(Mutex::new(0));
        let dispatcher = Dispatcher::new(vec![Box::new(Offline {
            calls: calls.clone(),
        })]);
        let mut store = InMemoryReviewStore::default();
        store
            .enqueue_system(
                "offline",
                &Alert::system(AlertKind::ApiError, "t", "b"),
                NOW,
            )
            .unwrap();
        let alert = Alert::system(AlertKind::LoginLost, "需要重新登录", "请登录");
        dispatcher.enqueue_system(&mut store, &alert, NOW);
        dispatcher.flush(&mut store, NOW).unwrap();
        assert_eq!(*calls.lock().unwrap(), 1, "两条系统消息只试了一次");
        let due = store.due_system_outbox(NOW).unwrap();
        let attempts: Vec<u32> = due.iter().map(|item| item.attempts).collect();
        assert_eq!(attempts, [0, 0], "都不记次数");
    }

    /// 配置不对（比如 appsecret 错了）：每条都会失败
    struct BadConfig;
    impl Notifier for BadConfig {
        fn id(&self) -> &'static str {
            "bad-config"
        }
        fn send(&self, _alert: &Alert) -> Result<(), NotifyError> {
            Err(NotifyError::Misconfigured {
                reason: "appsecret 不对".into(),
            })
        }
    }

    /// 配置不对的渠道：这一批暂停、不记次数（修好后马上能补发，不会耗光重试），原因交给宿主显示
    #[test]
    fn misconfigured_channel_pauses_without_counting() {
        const NOW: i64 = 1_800_000_000_000;
        let dispatcher = Dispatcher::new(vec![Box::new(BadConfig)]);
        let mut store = InMemoryReviewStore::default();
        let reviews: Vec<Review> = (1..=2)
            .map(|id| Review {
                key: format!("dp:{id}"),
                feedback_id: id,
                ..review("难吃", 1.0)
            })
            .collect();
        store
            .ingest(
                &reviews,
                &bad_rules(),
                &dispatcher.ids(),
                IngestMode::Alert,
                NOW,
            )
            .unwrap();
        let results = dispatcher.plan(&mut store, NOW).unwrap().run();
        assert_eq!(
            results.channel_health(),
            [(
                "bad-config",
                ChannelHealth::Misconfigured("appsecret 不对".into())
            )]
        );
        assert_eq!(
            results.apply(&mut store, NOW).unwrap(),
            FlushReport { sent: 0, failed: 0 }
        );
        let attempts: Vec<u32> = store
            .due_outbox(NOW)
            .unwrap()
            .iter()
            .map(|item| item.attempts)
            .collect();
        assert_eq!(attempts, [0, 0], "都还在、不记次数，下一轮马上能发");
    }

    /// 取出一批不联网、不改发件箱；发出去以后把结果交回来才记
    #[test]
    fn plan_run_apply_are_separate_steps() {
        let got = Arc::new(Mutex::new(vec![]));
        let dispatcher = Dispatcher::new(vec![Box::new(Fake {
            id: "good",
            ok: true,
            got: got.clone(),
        })]);
        let mut store = InMemoryReviewStore::default();
        store
            .ingest(
                &[review("难吃", 1.0)],
                &bad_rules(),
                &dispatcher.ids(),
                IngestMode::Alert,
                0,
            )
            .unwrap();
        let delivery = dispatcher.plan(&mut store, 0).unwrap();
        assert!(!delivery.is_empty());
        assert!(got.lock().unwrap().is_empty(), "取出来还没发");
        let results = delivery.run();
        assert_eq!(got.lock().unwrap().len(), 1, "run 才发");
        assert_eq!(
            store.due_outbox(0).unwrap().len(),
            1,
            "结果交回来之前还是待发"
        );
        assert_eq!(
            results.apply(&mut store, 0).unwrap(),
            FlushReport { sent: 1, failed: 0 }
        );
        assert!(store.due_outbox(0).unwrap().is_empty(), "记成已发");
    }

    /// 系统消息发的路上被相反的消息顶掉了：结果回来不再改它，不能把作废的又变回待发
    #[test]
    fn superseded_while_in_flight_stays_superseded() {
        const NOW: i64 = 1_800_000_000_000;
        let dispatcher = Dispatcher::new(vec![Box::new(Fake {
            id: "bad",
            ok: false,
            got: Arc::default(),
        })]);
        let mut store = InMemoryReviewStore::default();
        let lost = Alert::system(AlertKind::LoginLost, "掉线", "b");
        dispatcher.enqueue_system(&mut store, &lost, NOW);
        let delivery = dispatcher.plan(&mut store, NOW).unwrap();
        // 在路上时恢复了：「已恢复」顶掉还没发出去的「掉线」
        let restored = Alert::system(AlertKind::LoginRestored, "恢复", "b");
        dispatcher.enqueue_system(&mut store, &restored, NOW);
        delivery.run().apply(&mut store, NOW).unwrap();
        let later: Vec<String> = store
            .due_system_outbox(NOW + 3_600_000)
            .unwrap()
            .into_iter()
            .map(|item| item.alert.title)
            .collect();
        assert_eq!(later, ["恢复"], "掉线那条不会再发");
    }
}
