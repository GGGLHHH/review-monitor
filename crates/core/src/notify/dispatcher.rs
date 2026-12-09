//! 把提醒分发给启用的渠道：新差评走发件箱（可重试），系统消息直接发。
use super::alert::Alert;
use super::notifier::Notifier;
#[cfg(windows)]
use super::toast_notifier::ToastNotifier;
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

    /// 按配置里启用的 id 构建渠道
    pub fn build(enabled: &[String]) -> Self {
        #[cfg_attr(
            not(windows),
            expect(
                unused_mut,
                reason = "非 Windows 上没有内置渠道（安卓的通知由 rm-ffi 另外接），notifiers 不会被改"
            )
        )]
        let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
        for id in enabled {
            match id.as_str() {
                #[cfg(windows)]
                "toast" => notifiers.push(Box::new(ToastNotifier::default())),
                other => tracing::warn!("未知推送渠道 {other}，已忽略"),
            }
        }
        Self::new(notifiers)
    }

    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.notifiers.iter().map(|n| n.id()).collect()
    }

    /// 发出所有到期的发件项；某个渠道失败不影响其他渠道
    pub fn flush(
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
                    tracing::warn!("推送失败 {} {}: {e:#}", item.notifier, item.review_key);
                    store.mark_failed(item.id, now_ms, &format!("{e:#}"))?;
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    /// 系统消息（掉线、恢复、接口异常）：直接发给所有渠道，不进发件箱
    pub fn system(&self, alert: &Alert) {
        for notifier in &self.notifiers {
            if let Err(e) = notifier.send(alert) {
                tracing::warn!("系统消息推送失败 {}: {e:#}", notifier.id());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::{InMemoryReviewStore, IngestMode};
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
        fn send(&self, alert: &Alert) -> anyhow::Result<()> {
            self.got.lock().unwrap().push(alert.title.clone());
            if self.ok {
                Ok(())
            } else {
                anyhow::bail!("down")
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
}
