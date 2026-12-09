//! 把提醒分发给启用的渠道：新差评、系统消息都走发件箱（失败了按 1 / 5 / 15 / 15 分钟重试）。
use super::alert::Alert;
use super::notifier::Notifier;
use crate::diagnostics;
use crate::monitoring::{ReviewStore, StoreError};

pub struct Dispatcher {
    notifiers: Vec<Box<dyn Notifier>>,
}

/// 一次 [`Dispatcher::flush`] 的结果
#[derive(Debug, Default, PartialEq)]
pub struct FlushReport {
    pub sent: u32,
    pub failed: u32,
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
        let mut report = self.flush_reviews(store, now_ms)?;
        let system = self.flush_system(store, now_ms)?;
        report.sent += system.sent;
        report.failed += system.failed;
        Ok(report)
    }

    fn flush_reviews(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
    ) -> Result<FlushReport, StoreError> {
        let mut report = FlushReport::default();
        for item in store.due_outbox(now_ms)? {
            let Some(notifier) = self.notifiers.iter().find(|n| n.id() == item.notifier) else {
                continue; // 渠道已被关闭：保留在发件箱，重新启用后继续发
            };
            let Some(review) = store.get_review(&item.review_key)? else {
                store.mark_failed(item.id, now_ms, "评价不存在")?;
                continue;
            };
            match notifier.send(&Alert::from_review(&review)) {
                Ok(()) => {
                    store.mark_sent(item.id)?;
                    report.sent += 1;
                }
                Err(e) => {
                    tracing::warn!("推送失败 {} {}: {e}", item.notifier, item.review_key);
                    store.mark_failed(item.id, now_ms, &e.to_string())?;
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    fn flush_system(
        &self,
        store: &mut dyn ReviewStore,
        now_ms: i64,
    ) -> Result<FlushReport, StoreError> {
        let mut report = FlushReport::default();
        for item in store.due_system_outbox(now_ms)? {
            let Some(notifier) = self.notifiers.iter().find(|n| n.id() == item.notifier) else {
                continue; // 渠道已被关闭：保留在发件箱，重新启用后继续发
            };
            match notifier.send(&item.alert) {
                Ok(()) => {
                    store.mark_system_sent(item.id)?;
                    report.sent += 1;
                }
                Err(e) => {
                    tracing::warn!("系统消息推送失败 {}: {e}", item.notifier);
                    store.mark_system_failed(item.id, now_ms, &e.to_string())?;
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    /// 系统消息（掉线、恢复、接口异常）：给每个渠道入系统发件箱，再马上发（Windows 通知照旧立刻弹）；
    /// 没发出去的按发件箱规则重试。入队失败就直接发一次，不重试
    pub fn system(&self, store: &mut dyn ReviewStore, alert: &Alert, now_ms: i64) {
        for notifier in &self.notifiers {
            if let Err(e) = store.enqueue_system(notifier.id(), alert, now_ms) {
                tracing::warn!(
                    "系统消息入队失败 {}，改为直接发一次: {}",
                    notifier.id(),
                    diagnostics::error_chain(&e)
                );
                if let Err(e) = notifier.send(alert) {
                    tracing::warn!("系统消息推送失败 {}: {e}", notifier.id());
                }
            }
        }
        if let Err(e) = self.flush_system(store, now_ms) {
            tracing::error!("系统消息推送出错: {}", diagnostics::error_chain(&e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::{InMemoryReviewStore, IngestMode};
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

    /// 记下收到的标题；ok=false 时每次都失败
    struct Fake {
        id: &'static str,
        ok: bool,
        got: Arc<Mutex<Vec<String>>>,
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
                Err(NotifyError::Unreachable {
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
}
