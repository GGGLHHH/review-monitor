//! 评价存储的内存实现。
use super::review_store::{
    IngestMode, OutboxItem, OutboxState, OutboxStatus, ReviewFilter, ReviewStore, StoreError,
    StoredReview, SystemOutboxItem,
};
use super::store_id::StoreId;
use crate::notify::{AfterFailure, Alert};
use crate::reviews::{Review, Rules};
use chrono::{Local, TimeZone};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// 内存里的评价存储：没配数据库时可以用它起服务，测试也用它。
///
/// 克隆出的句柄共享同一份数据（`Arc`），像同一个库文件被再次打开：测试里用它模拟重启。
#[derive(Clone, Default)]
pub struct InMemoryReviewStore {
    data: Arc<Mutex<Data>>,
}

#[derive(Default)]
struct Data {
    reviews: HashMap<String, StoredReview>,
    /// 按 id 递增排列
    outbox: Vec<OutboxRow>,
    last_outbox_id: i64,
    /// 按 id 递增排列
    system_outbox: Vec<SystemOutboxRow>,
    last_system_outbox_id: i64,
    state: HashMap<String, String>,
    store_ids: Vec<StoreId>,
    /// 首次基线之外、可提醒的评价 key（改阈值后补发件箱时用，基线评价永不补）
    alertable: HashSet<String>,
}

struct OutboxRow {
    id: i64,
    review_key: String,
    notifier: String,
    delivery: Delivery,
}

/// 系统消息发件箱的一行。和 SQLite 版一样只留类型、标题、正文
struct SystemOutboxRow {
    id: i64,
    notifier: String,
    alert: Alert,
    /// 入队时间（毫秒），过期按它算
    created_ms: i64,
    delivery: Delivery,
}

/// 一个发件项的发送进度（两个发件箱共用）
struct Delivery {
    state: OutboxState,
    /// 发过几次（成功那次也算）
    attempts: u32,
    next_at_ms: i64,
}

impl Delivery {
    fn new(now_ms: i64) -> Self {
        Self {
            state: OutboxState::Pending,
            attempts: 0,
            next_at_ms: now_ms,
        }
    }

    fn is_due(&self, now_ms: i64) -> bool {
        self.state == OutboxState::Pending && self.next_at_ms <= now_ms
    }

    fn sent(&mut self) {
        self.state = OutboxState::Sent;
        self.attempts += 1;
    }

    /// 记一次失败：按 [`AfterFailure`] 排下一次或放弃
    fn failed(&mut self, now_ms: i64, policy: fn(u32, i64) -> AfterFailure) {
        self.attempts += 1;
        match policy(self.attempts, now_ms) {
            AfterFailure::RetryAt { next_at_ms } => self.next_at_ms = next_at_ms,
            AfterFailure::GiveUp => self.state = OutboxState::GaveUp,
        }
    }

    /// 还没发出就不再发了（作废、过期）
    fn drop_pending(&mut self, state: OutboxState) -> bool {
        if self.state != OutboxState::Pending {
            return false;
        }
        self.state = state;
        true
    }

    fn status(&self) -> OutboxStatus {
        OutboxStatus {
            state: self.state,
            attempts: self.attempts,
            next_at_ms: self.next_at_ms,
        }
    }
}

impl Data {
    /// 同一条评价、同一个渠道只入队一次（和 SQLite 版的 UNIQUE 约束一致）
    fn enqueue(&mut self, review_key: &str, notifier: &str, now_ms: i64) {
        let queued = self
            .outbox
            .iter()
            .any(|row| row.review_key == review_key && row.notifier == notifier);
        if queued {
            return;
        }
        self.last_outbox_id += 1;
        self.outbox.push(OutboxRow {
            id: self.last_outbox_id,
            review_key: review_key.to_string(),
            notifier: notifier.to_string(),
            delivery: Delivery::new(now_ms),
        });
    }

    fn outbox_row(&mut self, id: i64) -> Result<&mut OutboxRow, StoreError> {
        self.outbox
            .iter_mut()
            .find(|row| row.id == id)
            .ok_or(StoreError::OutboxItemMissing { id })
    }

    fn system_outbox_row(&mut self, id: i64) -> Result<&mut SystemOutboxRow, StoreError> {
        self.system_outbox
            .iter_mut()
            .find(|row| row.id == id)
            .ok_or(StoreError::OutboxItemMissing { id })
    }

    fn set_read(&mut self, key: &str, read: bool) {
        if let Some(stored) = self.reviews.get_mut(key) {
            stored.read = read;
        }
    }
}

impl InMemoryReviewStore {
    fn data(&self) -> Result<MutexGuard<'_, Data>, StoreError> {
        self.data.lock().map_err(|_| StoreError::Backend {
            source: "内存评价库的锁已中毒（之前有人持锁时 panic 过）".into(),
        })
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl ReviewStore for InMemoryReviewStore {
    fn ingest(
        &mut self,
        reviews: &[Review],
        rules: &Rules,
        notifiers: &[&str],
        mode: IngestMode,
        now_ms: i64,
    ) -> Result<Vec<Review>, StoreError> {
        let mut data = self.data()?;
        let mut fresh = Vec::new();
        for review in reviews {
            if let Some(stored) = data.reviews.get_mut(&review.key) {
                // 和 SQLite 版一样：刷新回复状态、星级、内容，按当前规则重新判定
                stored.review.replied = review.replied;
                stored.review.star = review.star;
                stored.review.content.clone_from(&review.content);
                stored.is_bad = rules.is_bad(&stored.review);
                continue;
            }
            let is_bad = rules.is_bad(review);
            data.reviews.insert(
                review.key.clone(),
                StoredReview {
                    review: review.clone(),
                    is_bad,
                    read: false,
                    first_seen: Local
                        .timestamp_millis_opt(now_ms)
                        .single()
                        .unwrap_or_else(Local::now),
                },
            );
            if mode == IngestMode::Alert {
                data.alertable.insert(review.key.clone());
            }
            if is_bad {
                if mode == IngestMode::Alert {
                    for notifier in notifiers {
                        data.enqueue(&review.key, notifier, now_ms);
                    }
                }
                fresh.push(review.clone());
            }
        }
        Ok(fresh)
    }

    fn get_review(&self, key: &str) -> Result<Option<Review>, StoreError> {
        Ok(self
            .data()?
            .reviews
            .get(key)
            .map(|stored| stored.review.clone()))
    }

    fn recent(&self, limit: u32, filter: ReviewFilter) -> Result<Vec<StoredReview>, StoreError> {
        let data = self.data()?;
        let mut list: Vec<StoredReview> = data
            .reviews
            .values()
            .filter(|stored| match filter {
                ReviewFilter::All => true,
                ReviewFilter::BadOnly => stored.is_bad,
            })
            .cloned()
            .collect();
        list.sort_by_key(|stored| Reverse(stored.review.add_time));
        list.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(list)
    }

    fn unread_bad_count(&self) -> Result<u32, StoreError> {
        let data = self.data()?;
        let unread = data
            .reviews
            .values()
            .filter(|stored| stored.is_bad && !stored.read)
            .count();
        Ok(count(unread))
    }

    fn mark_read(&mut self, key: &str) -> Result<(), StoreError> {
        self.data()?.set_read(key, true);
        Ok(())
    }

    fn mark_unread(&mut self, key: &str) -> Result<(), StoreError> {
        self.data()?.set_read(key, false);
        Ok(())
    }

    fn mark_all_read(&mut self) -> Result<(), StoreError> {
        for stored in self.data()?.reviews.values_mut() {
            stored.read = true;
        }
        Ok(())
    }

    fn reclassify(&mut self, rules: &Rules) -> Result<(), StoreError> {
        for stored in self.data()?.reviews.values_mut() {
            stored.is_bad = rules.is_bad(&stored.review);
        }
        Ok(())
    }

    fn enqueue_alertable(&mut self, notifiers: &[&str], now_ms: i64) -> Result<u32, StoreError> {
        let mut data = self.data()?;
        let keys: Vec<String> = data
            .reviews
            .values()
            .filter(|stored| stored.is_bad && data.alertable.contains(&stored.review.key))
            .map(|stored| stored.review.key.clone())
            .collect();
        let before = data.outbox.len();
        for key in keys {
            for notifier in notifiers {
                data.enqueue(&key, notifier, now_ms);
            }
        }
        Ok(count(data.outbox.len() - before))
    }

    fn due_outbox(&self, now_ms: i64) -> Result<Vec<OutboxItem>, StoreError> {
        let data = self.data()?;
        let due = data
            .outbox
            .iter()
            .filter(|row| row.delivery.is_due(now_ms))
            .map(|row| OutboxItem {
                id: row.id,
                review_key: row.review_key.clone(),
                notifier: row.notifier.clone(),
                attempts: row.delivery.attempts,
            })
            .collect();
        Ok(due)
    }

    fn mark_sent(&mut self, id: i64) -> Result<(), StoreError> {
        let mut data = self.data()?;
        data.outbox_row(id)?.delivery.sent();
        Ok(())
    }

    /// 失败原因只有 SQLite 版存（给人查库用），这里不留
    fn mark_failed(&mut self, id: i64, now_ms: i64, _error: &str) -> Result<(), StoreError> {
        let mut data = self.data()?;
        data.outbox_row(id)?
            .delivery
            .failed(now_ms, AfterFailure::for_review_attempt);
        Ok(())
    }

    fn outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError> {
        Ok(self.data()?.outbox_row(id)?.delivery.status())
    }

    fn enqueue_system(
        &mut self,
        notifier: &str,
        alert: &Alert,
        now_ms: i64,
    ) -> Result<i64, StoreError> {
        let mut data = self.data()?;
        if let Some(superseded) = alert.kind.supersedes() {
            for row in &mut data.system_outbox {
                if row.notifier == notifier && row.alert.kind == superseded {
                    row.delivery.drop_pending(OutboxState::Superseded);
                }
            }
        }
        data.last_system_outbox_id += 1;
        let id = data.last_system_outbox_id;
        data.system_outbox.push(SystemOutboxRow {
            id,
            notifier: notifier.to_string(),
            alert: Alert::system(alert.kind, alert.title.clone(), alert.body.clone()),
            created_ms: now_ms,
            delivery: Delivery::new(now_ms),
        });
        Ok(id)
    }

    fn due_system_outbox(&self, now_ms: i64) -> Result<Vec<SystemOutboxItem>, StoreError> {
        let data = self.data()?;
        let due = data
            .system_outbox
            .iter()
            .filter(|row| row.delivery.is_due(now_ms))
            .map(|row| SystemOutboxItem {
                id: row.id,
                notifier: row.notifier.clone(),
                alert: row.alert.clone(),
                attempts: row.delivery.attempts,
            })
            .collect();
        Ok(due)
    }

    fn mark_system_sent(&mut self, id: i64) -> Result<(), StoreError> {
        let mut data = self.data()?;
        data.system_outbox_row(id)?.delivery.sent();
        Ok(())
    }

    /// 失败原因只有 SQLite 版存（给人查库用），这里不留
    fn mark_system_failed(&mut self, id: i64, now_ms: i64, _error: &str) -> Result<(), StoreError> {
        let mut data = self.data()?;
        data.system_outbox_row(id)?
            .delivery
            .failed(now_ms, AfterFailure::for_attempt);
        Ok(())
    }

    fn system_outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError> {
        Ok(self.data()?.system_outbox_row(id)?.delivery.status())
    }

    fn expire_system_outbox(&mut self, created_before_ms: i64) -> Result<u32, StoreError> {
        let mut data = self.data()?;
        let mut expired = 0;
        for row in &mut data.system_outbox {
            if row.created_ms < created_before_ms && row.delivery.drop_pending(OutboxState::Expired)
            {
                expired += 1;
            }
        }
        Ok(expired)
    }

    fn gave_up_count(&self) -> Result<u32, StoreError> {
        let data = self.data()?;
        let reviews_gave_up = data
            .outbox
            .iter()
            .filter(|row| row.delivery.state == OutboxState::GaveUp)
            .count();
        let system_gave_up = data
            .system_outbox
            .iter()
            .filter(|row| row.delivery.state == OutboxState::GaveUp)
            .count();
        Ok(count(reviews_gave_up + system_gave_up))
    }

    fn cached_store_ids(&self) -> Result<Vec<StoreId>, StoreError> {
        Ok(self.data()?.store_ids.clone())
    }

    fn set_cached_store_ids(&mut self, ids: &[StoreId]) -> Result<(), StoreError> {
        self.data()?.store_ids = ids.to_vec();
        Ok(())
    }

    fn get_state(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.data()?.state.get(key).cloned())
    }

    fn set_state(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        self.data()?
            .state
            .insert(key.to_string(), value.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::review_store_contract;

    #[test]
    fn ingest_dedupes_same_key() {
        review_store_contract::ingest_dedupes_same_key(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn same_id_on_two_platforms_is_distinct() {
        review_store_contract::same_id_on_two_platforms_is_distinct(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn read_flags_toggle_and_count() {
        review_store_contract::read_flags_toggle_and_count(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn baseline_skips_outbox() {
        review_store_contract::baseline_skips_outbox(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn review_outbox_keeps_retrying() {
        review_store_contract::review_outbox_keeps_retrying(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn outbox_rows_per_notifier() {
        review_store_contract::outbox_rows_per_notifier(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn existing_review_refreshes_replied() {
        review_store_contract::existing_review_refreshes_replied(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn state_values_overwrite() {
        review_store_contract::state_values_overwrite(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn reclassify_relabels_without_outbox() {
        review_store_contract::reclassify_relabels_without_outbox(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn enqueue_alertable_backfills_current_bad() {
        review_store_contract::enqueue_alertable_backfills_current_bad(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn rescored_review_is_reevaluated() {
        review_store_contract::rescored_review_is_reevaluated(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn enqueue_alertable_after_reclassify() {
        review_store_contract::enqueue_alertable_after_reclassify(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn unknown_outbox_id_is_missing() {
        review_store_contract::unknown_outbox_id_is_missing(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn cached_store_ids_roundtrip() {
        review_store_contract::cached_store_ids_roundtrip(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn system_outbox_keeps_alert_text() {
        review_store_contract::system_outbox_keeps_alert_text(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn system_outbox_retries_then_gives_up() {
        review_store_contract::system_outbox_retries_then_gives_up(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn gave_up_count_includes_system_outbox() {
        review_store_contract::gave_up_count_includes_system_outbox(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn unknown_system_outbox_id_is_missing() {
        review_store_contract::unknown_system_outbox_id_is_missing(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn restored_supersedes_pending_login_lost() {
        review_store_contract::restored_supersedes_pending_login_lost(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn login_lost_supersedes_pending_restored() {
        review_store_contract::login_lost_supersedes_pending_restored(
            &mut InMemoryReviewStore::default(),
        );
    }

    #[test]
    fn stale_system_outbox_expires() {
        review_store_contract::stale_system_outbox_expires(&mut InMemoryReviewStore::default());
    }

    #[test]
    fn clones_share_data() {
        let mut first = InMemoryReviewStore::default();
        let second = first.clone();
        first.set_state("k", "v").unwrap();
        assert_eq!(second.get_state("k").unwrap().as_deref(), Some("v"));
    }
}
