//! 把提醒分发给启用的渠道：新差评、系统消息都走发件箱（失败了按 1 / 5 / 15 / 15 分钟重试）。
//!
//! 渠道连不上（[`NotifyError::Unreachable`]：断网、超时）时，同一轮发送里这个渠道剩下的项都先不发，
//! 也不记失败次数，留到下一轮：每条都等一次超时会把主线程卡住好久，断网也不该把重试次数耗光。
use super::alert::Alert;
use super::notifier::{Notifier, NotifyError};
use crate::diagnostics;
use crate::monitoring::{ReviewStore, StoreError};

/// 系统消息入队后超过这么久（毫秒）还没发出去就过期不发：掉线、恢复这类状态早已过时，发出去只会误导人
const SYSTEM_ALERT_MAX_AGE_MS: i64 = 30 * 60_000;

pub struct Dispatcher {
    notifiers: Vec<Box<dyn Notifier>>,
}

/// 一次 [`Dispatcher::flush`] 的结果。连不上、留到下一轮的项两边都不算
#[derive(Debug, Default, PartialEq)]
pub struct FlushReport {
    pub sent: u32,
    pub failed: u32,
}

/// 一轮发送里已经连不上的渠道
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
    /// 渠道连不上：这一轮不再试它，不记次数
    Deferred,
}

impl Dispatcher {
    #[must_use]
    pub fn new(notifiers: Vec<Box<dyn Notifier>>) -> Self {
        Self { notifiers }
    }

    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.notifiers.iter().map(|n| n.id()).collect()
    }

    /// 发出所有到期的发件项（先评价、后系统消息）；某个渠道失败不影响其他渠道
    pub fn flush(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
    ) -> Result<FlushReport, StoreError> {
        let mut offline = OfflineChannels::default();
        let mut report = self.flush_reviews(store, now_ms, &mut offline)?;
        let system = self.flush_system(store, now_ms, &mut offline)?;
        report.sent += system.sent;
        report.failed += system.failed;
        Ok(report)
    }

    /// 发一条；渠道这一轮已经连不上就不发
    fn attempt(notifier: &dyn Notifier, alert: &Alert, offline: &mut OfflineChannels) -> Attempt {
        if offline.contains(notifier.id()) {
            return Attempt::Deferred;
        }
        match notifier.send(alert) {
            Ok(()) => Attempt::Sent,
            Err(NotifyError::Unreachable { reason }) => {
                tracing::warn!("{} 连不上，本轮剩下的先不发: {reason}", notifier.id());
                offline.add(notifier.id());
                Attempt::Deferred
            }
            Err(e) => Attempt::Failed(e),
        }
    }

    fn flush_reviews(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
        offline: &mut OfflineChannels,
    ) -> Result<FlushReport, StoreError> {
        let mut report = FlushReport::default();
        for item in store.due_outbox(now_ms)? {
            let Some(notifier) = self.notifiers.iter().find(|n| n.id() == item.notifier) else {
                continue; // 渠道已被关闭：保留在发件箱，重新启用后继续发
            };
            if offline.contains(notifier.id()) {
                continue;
            }
            let Some(review) = store.get_review(&item.review_key)? else {
                store.mark_failed(item.id, now_ms, "评价不存在")?;
                continue;
            };
            match Self::attempt(notifier.as_ref(), &Alert::from_review(&review), offline) {
                Attempt::Sent => {
                    store.mark_sent(item.id)?;
                    report.sent += 1;
                }
                Attempt::Failed(e) => {
                    tracing::warn!("推送失败 {} {}: {e}", item.notifier, item.review_key);
                    store.mark_failed(item.id, now_ms, &e.to_string())?;
                    report.failed += 1;
                }
                Attempt::Deferred => {}
            }
        }
        Ok(report)
    }

    fn flush_system(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
        offline: &mut OfflineChannels,
    ) -> Result<FlushReport, StoreError> {
        let mut report = FlushReport::default();
        let expired = store.expire_system_outbox(now_ms - SYSTEM_ALERT_MAX_AGE_MS)?;
        if expired > 0 {
            tracing::info!("{expired} 条系统消息超过 30 分钟没发出去，已过期不发");
        }
        for item in store.due_system_outbox(now_ms)? {
            let Some(notifier) = self.notifiers.iter().find(|n| n.id() == item.notifier) else {
                continue; // 渠道已被关闭：保留在发件箱，重新启用后继续发
            };
            match Self::attempt(notifier.as_ref(), &item.alert, offline) {
                Attempt::Sent => {
                    store.mark_system_sent(item.id)?;
                    report.sent += 1;
                }
                Attempt::Failed(e) => {
                    tracing::warn!("系统消息推送失败 {}: {e}", item.notifier);
                    store.mark_system_failed(item.id, now_ms, &e.to_string())?;
                    report.failed += 1;
                }
                Attempt::Deferred => {}
            }
        }
        Ok(report)
    }

    /// 系统消息（掉线、恢复、接口异常）：给每个渠道入系统发件箱，再马上发（Windows 通知照旧立刻弹）；
    /// 没发出去的按发件箱规则重试。入队失败就直接发一次，不重试
    pub fn system(&self, store: &mut dyn ReviewStore, alert: &Alert, now_ms: i64) {
        let mut offline = OfflineChannels::default();
        for notifier in &self.notifiers {
            if let Err(e) = store.enqueue_system(notifier.id(), alert, now_ms) {
                tracing::warn!(
                    "系统消息入队失败 {}，改为直接发一次: {}",
                    notifier.id(),
                    diagnostics::error_chain(&e)
                );
                if let Attempt::Failed(e) = Self::attempt(notifier.as_ref(), alert, &mut offline) {
                    tracing::warn!("系统消息推送失败 {}: {e}", notifier.id());
                }
            }
        }
        if let Err(e) = self.flush_system(store, now_ms, &mut offline) {
            tracing::error!("系统消息推送出错: {}", diagnostics::error_chain(&e));
        }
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
        dispatcher.system(&mut store, &alert, NOW);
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
        dispatcher.system(&mut store, &alert, NOW);
        assert_eq!(*calls.lock().unwrap(), 1, "两条系统消息只试了一次");
        let due = store.due_system_outbox(NOW).unwrap();
        let attempts: Vec<u32> = due.iter().map(|item| item.attempts).collect();
        assert_eq!(attempts, [0, 0], "都不记次数");
    }
}
