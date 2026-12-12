//! 评价存储的 SQLite 实现：评价表（去重）+ 推送发件箱、系统消息发件箱（重试）+ 状态键值。
//!
//! 旧的三张表（reviews、outbox、state）和旧版（rm-core 里的 `Store`）一字不差，`system_outbox` 是新加的表：
//! 升级、退回旧版都能直接打开同一个 `data.db`（旧版不碰新表）。
use chrono::{DateTime, Local, TimeZone};
use rm_core::monitoring::{
    IngestMode, OutboxItem, OutboxState, OutboxStatus, ReviewFilter, ReviewStore, StoreError,
    StoreId, StoredReview, SystemOutboxItem,
};
use rm_core::notify::{AfterFailure, Alert, AlertKind};
use rm_core::reviews::Rules;
use rm_core::{Platform, Review};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;

/// state 键：上次取到的门店，JSON 字符串数组；空串表示没有
const STORE_IDS_KEY: &str = "pois";

pub struct SqliteReviewStore {
    connection: Connection,
}

/// rusqlite 的错误装进端口的错误里（孤儿规则不让给 `StoreError` 写 `From<rusqlite::Error>`）
fn backend(error: rusqlite::Error) -> StoreError {
    StoreError::Backend {
        source: Box::new(error),
    }
}

impl SqliteReviewStore {
    /// 打开（没有就新建）库文件，缺的表补上
    ///
    /// # Errors
    ///
    /// 打不开文件、建表失败。
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::init(Connection::open(path).map_err(backend)?)
    }

    /// 只在内存里的库（测试用）
    ///
    /// # Errors
    ///
    /// 建表失败。
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory().map_err(backend)?)
    }

    fn init(connection: Connection) -> Result<Self, StoreError> {
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS reviews(
               key TEXT PRIMARY KEY, platform TEXT NOT NULL, feedback_id INTEGER NOT NULL,
               add_time INTEGER NOT NULL, star REAL NOT NULL, content TEXT NOT NULL,
               replied INTEGER NOT NULL, source TEXT NOT NULL, poi_name TEXT NOT NULL,
               user_name TEXT NOT NULL, is_bad INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0,
               alertable INTEGER NOT NULL DEFAULT 0, first_seen INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS reviews_time ON reviews(add_time DESC);
             CREATE TABLE IF NOT EXISTS outbox(
               id INTEGER PRIMARY KEY AUTOINCREMENT, review_key TEXT NOT NULL, notifier TEXT NOT NULL,
               status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
               next_at INTEGER NOT NULL, last_error TEXT,
               UNIQUE(review_key, notifier));
             CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS system_outbox(
               id INTEGER PRIMARY KEY AUTOINCREMENT, notifier TEXT NOT NULL, kind TEXT NOT NULL,
               title TEXT NOT NULL, body TEXT NOT NULL,
               status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
               next_at INTEGER NOT NULL, last_error TEXT,
               created_at INTEGER NOT NULL DEFAULT 0);",
            )
            .map_err(backend)?;
        add_system_outbox_created_at(&connection)?;
        add_reviews_alertable(&connection)?;
        Ok(Self { connection })
    }

    /// 发件项现在的失败次数；没有这一项返回 [`StoreError::OutboxItemMissing`]
    fn outbox_attempts(&self, table: OutboxTable, id: i64) -> Result<u32, StoreError> {
        self.connection
            .query_row(
                &format!("SELECT attempts FROM {} WHERE id=?1", table.name()),
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?
            .ok_or(StoreError::OutboxItemMissing { id })
    }

    fn mark_outbox_sent(&mut self, table: OutboxTable, id: i64) -> Result<(), StoreError> {
        let updated = self
            .connection
            .execute(
                &format!(
                    "UPDATE {} SET status='sent', attempts=attempts+1, last_error=NULL WHERE id=?1",
                    table.name()
                ),
                [id],
            )
            .map_err(backend)?;
        if updated == 0 {
            return Err(StoreError::OutboxItemMissing { id });
        }
        Ok(())
    }

    fn mark_outbox_failed(
        &mut self,
        table: OutboxTable,
        id: i64,
        now_ms: i64,
        error: &str,
    ) -> Result<(), StoreError> {
        let attempts = self.outbox_attempts(table, id)? + 1;
        let name = table.name();
        // 差评提醒一直重试到发出去；系统消息失败几次就放弃
        let after = match table {
            OutboxTable::Reviews => AfterFailure::for_review_attempt(attempts, now_ms),
            OutboxTable::System => AfterFailure::for_attempt(attempts, now_ms),
        };
        match after {
            AfterFailure::GiveUp => self.connection.execute(
                &format!(
                    "UPDATE {name} SET status='gave_up', attempts=?2, last_error=?3 WHERE id=?1"
                ),
                params![id, attempts, error],
            ),
            AfterFailure::RetryAt { next_at_ms } => self.connection.execute(
                &format!("UPDATE {name} SET attempts=?2, next_at=?3, last_error=?4 WHERE id=?1"),
                params![id, attempts, next_at_ms, error],
            ),
        }
        .map_err(backend)?;
        Ok(())
    }

    fn outbox_status_in(&self, table: OutboxTable, id: i64) -> Result<OutboxStatus, StoreError> {
        let row = self
            .connection
            .query_row(
                &format!(
                    "SELECT status, attempts, next_at FROM {} WHERE id=?1",
                    table.name()
                ),
                [id],
                |row| {
                    Ok(OutboxRow {
                        status: row.get(0)?,
                        attempts: row.get(1)?,
                        next_at_ms: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(backend)?
            .ok_or(StoreError::OutboxItemMissing { id })?;
        let state: OutboxState = row.status.parse().map_err(|e| StoreError::Backend {
            source: Box::new(e),
        })?;
        Ok(OutboxStatus {
            state,
            attempts: row.attempts,
            next_at_ms: row.next_at_ms,
        })
    }
}

/// 早先建的 system_outbox 没有入队时间列，补上。旧行不知道什么时候入队，记 0：下次发件时当作过期，
/// 本来也是早该发掉的消息。旧版不读这张表，加列不影响退回旧版
fn add_system_outbox_created_at(connection: &Connection) -> Result<(), StoreError> {
    let has_column: bool = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('system_outbox') WHERE name='created_at'",
            [],
            |row| row.get(0),
        )
        .map_err(backend)?;
    if !has_column {
        connection
            .execute_batch(
                "ALTER TABLE system_outbox ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;",
            )
            .map_err(backend)?;
    }
    Ok(())
}

/// 早先建的 reviews 表没有 alertable 列，补上。旧行记 0：升级前就在库里的历史评价当作基线，
/// 不会在升级那一刻被一次性补推出去（避免突然给关注者群发一堆旧差评）。旧版不读这一列，加列不影响退回旧版
fn add_reviews_alertable(connection: &Connection) -> Result<(), StoreError> {
    let has_column: bool = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('reviews') WHERE name='alertable'",
            [],
            |row| row.get(0),
        )
        .map_err(backend)?;
    if !has_column {
        connection
            .execute_batch("ALTER TABLE reviews ADD COLUMN alertable INTEGER NOT NULL DEFAULT 0;")
            .map_err(backend)?;
    }
    Ok(())
}

/// 哪个发件箱：两张表的状态列、重试列一样
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutboxTable {
    /// 新差评（旧版就有的 `outbox`）
    Reviews,
    /// 系统消息（新加的 `system_outbox`）
    System,
}

impl OutboxTable {
    fn name(self) -> &'static str {
        match self {
            Self::Reviews => "outbox",
            Self::System => "system_outbox",
        }
    }
}

impl ReviewStore for SqliteReviewStore {
    fn ingest(
        &mut self,
        reviews: &[Review],
        rules: &Rules,
        notifiers: &[&str],
        mode: IngestMode,
        now_ms: i64,
    ) -> Result<Vec<Review>, StoreError> {
        let transaction = self.connection.transaction().map_err(backend)?;
        let mut fresh = Vec::new();
        for review in reviews {
            let bad = rules.is_bad(review);
            let alertable = mode == IngestMode::Alert;
            let inserted = transaction.execute(
                "INSERT OR IGNORE INTO reviews(key,platform,feedback_id,add_time,star,content,replied,source,poi_name,user_name,is_bad,alertable,first_seen)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![review.key, review.platform.key_prefix(), review.feedback_id, review.add_time.timestamp_millis(),
                        review.star, review.content, review.replied, review.source, review.poi_name, review.user_name,
                        bad, alertable, now_ms],
            ).map_err(backend)?;
            if inserted == 0 {
                // 已有的评价：顾客可能改了评分、补了内容，回复状态也会变。刷新它们并按当前规则重新判定，
                // 变成差评的由 enqueue_alertable 按「可提醒」补进发件箱
                transaction
                    .execute(
                        "UPDATE reviews SET replied=?2, star=?3, content=?4, is_bad=?5 WHERE key=?1",
                        params![review.key, review.replied, review.star, review.content, bad],
                    )
                    .map_err(backend)?;
                continue;
            }
            if bad {
                if mode == IngestMode::Alert {
                    for notifier in notifiers {
                        transaction
                            .execute(
                                "INSERT OR IGNORE INTO outbox(review_key, notifier, next_at) VALUES(?1,?2,?3)",
                                params![review.key, notifier, now_ms],
                            )
                            .map_err(backend)?;
                    }
                }
                fresh.push(review.clone());
            }
        }
        transaction.commit().map_err(backend)?;
        Ok(fresh)
    }

    fn get_review(&self, key: &str) -> Result<Option<Review>, StoreError> {
        let stored = self
            .connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM reviews WHERE key=?1"),
                [key],
                row_to_stored,
            )
            .optional()
            .map_err(backend)?;
        Ok(stored.map(|stored| stored.review))
    }

    fn recent(&self, limit: u32, filter: ReviewFilter) -> Result<Vec<StoredReview>, StoreError> {
        let condition = match filter {
            ReviewFilter::All => "",
            ReviewFilter::BadOnly => "WHERE is_bad=1",
        };
        let sql =
            format!("SELECT {COLUMNS} FROM reviews {condition} ORDER BY add_time DESC LIMIT ?1");
        let mut statement = self.connection.prepare(&sql).map_err(backend)?;
        let rows = statement
            .query_map([limit], row_to_stored)
            .map_err(backend)?;
        let reviews: rusqlite::Result<Vec<StoredReview>> = rows.collect();
        reviews.map_err(backend)
    }

    fn unread_bad_count(&self) -> Result<u32, StoreError> {
        self.connection
            .query_row(
                "SELECT COUNT(*) FROM reviews WHERE is_bad=1 AND read=0",
                [],
                |row| row.get(0),
            )
            .map_err(backend)
    }

    fn mark_read(&mut self, key: &str) -> Result<(), StoreError> {
        self.connection
            .execute("UPDATE reviews SET read=1 WHERE key=?1", [key])
            .map_err(backend)?;
        Ok(())
    }

    fn mark_unread(&mut self, key: &str) -> Result<(), StoreError> {
        self.connection
            .execute("UPDATE reviews SET read=0 WHERE key=?1", [key])
            .map_err(backend)?;
        Ok(())
    }

    fn mark_all_read(&mut self) -> Result<(), StoreError> {
        self.connection
            .execute("UPDATE reviews SET read=1 WHERE read=0", [])
            .map_err(backend)?;
        Ok(())
    }

    fn reclassify(&mut self, rules: &Rules) -> Result<(), StoreError> {
        let all = self.recent(u32::MAX, ReviewFilter::All)?;
        let transaction = self.connection.transaction().map_err(backend)?;
        for stored in all {
            transaction
                .execute(
                    "UPDATE reviews SET is_bad=?2 WHERE key=?1",
                    params![stored.review.key, rules.is_bad(&stored.review)],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    fn enqueue_alertable(&mut self, notifiers: &[&str], now_ms: i64) -> Result<u32, StoreError> {
        let transaction = self.connection.transaction().map_err(backend)?;
        let mut enqueued = 0u32;
        for notifier in notifiers {
            let added = transaction
                .execute(
                    "INSERT OR IGNORE INTO outbox(review_key, notifier, next_at)
                     SELECT key, ?1, ?2 FROM reviews WHERE is_bad=1 AND alertable=1",
                    params![notifier, now_ms],
                )
                .map_err(backend)?;
            enqueued += u32::try_from(added).unwrap_or(u32::MAX);
        }
        transaction.commit().map_err(backend)?;
        Ok(enqueued)
    }

    fn due_outbox(&self, now_ms: i64) -> Result<Vec<OutboxItem>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, review_key, notifier, attempts FROM outbox WHERE status='pending' AND next_at<=?1 ORDER BY id",
        ).map_err(backend)?;
        let rows = statement
            .query_map([now_ms], |row| {
                Ok(OutboxItem {
                    id: row.get(0)?,
                    review_key: row.get(1)?,
                    notifier: row.get(2)?,
                    attempts: row.get(3)?,
                })
            })
            .map_err(backend)?;
        let items: rusqlite::Result<Vec<OutboxItem>> = rows.collect();
        items.map_err(backend)
    }

    fn mark_sent(&mut self, id: i64) -> Result<(), StoreError> {
        self.mark_outbox_sent(OutboxTable::Reviews, id)
    }

    fn mark_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError> {
        self.mark_outbox_failed(OutboxTable::Reviews, id, now_ms, error)
    }

    fn outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError> {
        self.outbox_status_in(OutboxTable::Reviews, id)
    }

    fn enqueue_system(
        &mut self,
        notifier: &str,
        alert: &Alert,
        now_ms: i64,
    ) -> Result<i64, StoreError> {
        let transaction = self.connection.transaction().map_err(backend)?;
        if let Some(superseded) = alert.kind.supersedes() {
            transaction
                .execute(
                    "UPDATE system_outbox SET status='superseded'
                     WHERE notifier=?1 AND kind=?2 AND status='pending'",
                    params![notifier, superseded.as_str()],
                )
                .map_err(backend)?;
        }
        transaction
            .execute(
                "INSERT INTO system_outbox(notifier, kind, title, body, next_at, created_at) VALUES(?1,?2,?3,?4,?5,?5)",
                params![notifier, alert.kind.as_str(), alert.title, alert.body, now_ms],
            )
            .map_err(backend)?;
        let id = transaction.last_insert_rowid();
        transaction.commit().map_err(backend)?;
        Ok(id)
    }

    fn due_system_outbox(&self, now_ms: i64) -> Result<Vec<SystemOutboxItem>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, notifier, kind, title, body, attempts FROM system_outbox WHERE status='pending' AND next_at<=?1 ORDER BY id",
        ).map_err(backend)?;
        let rows = statement
            .query_map([now_ms], |row| {
                let kind: String = row.get(2)?;
                // 不认识的类型（以后的版本写的）只影响点通知去哪，按接口异常算
                let kind: AlertKind = kind.parse().unwrap_or(AlertKind::ApiError);
                let title: String = row.get(3)?;
                let body: String = row.get(4)?;
                Ok(SystemOutboxItem {
                    id: row.get(0)?,
                    notifier: row.get(1)?,
                    alert: Alert::system(kind, title, body),
                    attempts: row.get(5)?,
                })
            })
            .map_err(backend)?;
        let items: rusqlite::Result<Vec<SystemOutboxItem>> = rows.collect();
        items.map_err(backend)
    }

    fn mark_system_sent(&mut self, id: i64) -> Result<(), StoreError> {
        self.mark_outbox_sent(OutboxTable::System, id)
    }

    fn mark_system_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError> {
        self.mark_outbox_failed(OutboxTable::System, id, now_ms, error)
    }

    fn system_outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError> {
        self.outbox_status_in(OutboxTable::System, id)
    }

    fn expire_system_outbox(&mut self, created_before_ms: i64) -> Result<u32, StoreError> {
        let expired = self
            .connection
            .execute(
                "UPDATE system_outbox SET status='expired' WHERE status='pending' AND created_at<?1",
                [created_before_ms],
            )
            .map_err(backend)?;
        Ok(u32::try_from(expired).unwrap_or(u32::MAX))
    }

    fn gave_up_count(&self) -> Result<u32, StoreError> {
        self.connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM outbox WHERE status='gave_up')
                      + (SELECT COUNT(*) FROM system_outbox WHERE status='gave_up')",
                [],
                |row| row.get(0),
            )
            .map_err(backend)
    }

    fn cached_store_ids(&self) -> Result<Vec<StoreId>, StoreError> {
        let text = self.get_state(STORE_IDS_KEY)?.unwrap_or_default();
        let ids: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
        Ok(ids.into_iter().map(StoreId::from).collect())
    }

    fn set_cached_store_ids(&mut self, ids: &[StoreId]) -> Result<(), StoreError> {
        let text = if ids.is_empty() {
            String::new()
        } else {
            let texts: Vec<&str> = ids.iter().map(StoreId::as_str).collect();
            serde_json::to_string(&texts).unwrap_or_default()
        };
        self.set_state(STORE_IDS_KEY, &text)
    }

    fn get_state(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.connection
            .query_row("SELECT v FROM state WHERE k=?1", [key], |row| row.get(0))
            .optional()
            .map_err(backend)
    }

    fn set_state(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        self.connection
            .execute(
                "INSERT INTO state(k,v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v",
                [key, value],
            )
            .map_err(backend)?;
        Ok(())
    }
}

/// outbox 表里的一行状态，`status` 还是库里的文本
struct OutboxRow {
    status: String,
    attempts: u32,
    next_at_ms: i64,
}

const COLUMNS: &str = "key,platform,feedback_id,add_time,star,content,replied,source,poi_name,user_name,is_bad,read,first_seen";

fn row_to_stored(row: &Row) -> rusqlite::Result<StoredReview> {
    let time_at = |index: usize| -> rusqlite::Result<DateTime<Local>> {
        let millis: i64 = row.get(index)?;
        Ok(Local
            .timestamp_millis_opt(millis)
            .single()
            .unwrap_or_else(Local::now))
    };
    let prefix: String = row.get(1)?;
    Ok(StoredReview {
        review: Review {
            key: row.get(0)?,
            platform: Platform::from_prefix(&prefix).unwrap_or(Platform::Meituan),
            feedback_id: row.get(2)?,
            add_time: time_at(3)?,
            star: row.get(4)?,
            content: row.get(5)?,
            replied: row.get(6)?,
            source: row.get(7)?,
            poi_name: row.get(8)?,
            user_name: row.get(9)?,
        },
        is_bad: row.get(10)?,
        read: row.get(11)?,
        first_seen: time_at(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};
    use rm_core::monitoring::{IngestMode, review_store_contract};
    use rm_core::notify::{Alert, AlertKind};
    use rm_core::{Platform, ReviewKey};

    #[test]
    fn ingest_dedupes_same_key() {
        review_store_contract::ingest_dedupes_same_key(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn same_id_on_two_platforms_is_distinct() {
        review_store_contract::same_id_on_two_platforms_is_distinct(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn read_flags_toggle_and_count() {
        review_store_contract::read_flags_toggle_and_count(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn baseline_skips_outbox() {
        review_store_contract::baseline_skips_outbox(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn review_outbox_keeps_retrying() {
        review_store_contract::review_outbox_keeps_retrying(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn outbox_rows_per_notifier() {
        review_store_contract::outbox_rows_per_notifier(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn existing_review_refreshes_replied() {
        review_store_contract::existing_review_refreshes_replied(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn state_values_overwrite() {
        review_store_contract::state_values_overwrite(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn reclassify_relabels_without_outbox() {
        review_store_contract::reclassify_relabels_without_outbox(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn enqueue_alertable_backfills_current_bad() {
        review_store_contract::enqueue_alertable_backfills_current_bad(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn rescored_review_is_reevaluated() {
        review_store_contract::rescored_review_is_reevaluated(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn enqueue_alertable_after_reclassify() {
        review_store_contract::enqueue_alertable_after_reclassify(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn unknown_outbox_id_is_missing() {
        review_store_contract::unknown_outbox_id_is_missing(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn cached_store_ids_roundtrip() {
        review_store_contract::cached_store_ids_roundtrip(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn system_outbox_keeps_alert_text() {
        review_store_contract::system_outbox_keeps_alert_text(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn system_outbox_retries_then_gives_up() {
        review_store_contract::system_outbox_retries_then_gives_up(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn gave_up_count_includes_system_outbox() {
        review_store_contract::gave_up_count_includes_system_outbox(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn unknown_system_outbox_id_is_missing() {
        review_store_contract::unknown_system_outbox_id_is_missing(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn restored_supersedes_pending_login_lost() {
        review_store_contract::restored_supersedes_pending_login_lost(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn login_lost_supersedes_pending_restored() {
        review_store_contract::login_lost_supersedes_pending_restored(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    #[test]
    fn stale_system_outbox_expires() {
        review_store_contract::stale_system_outbox_expires(
            &mut SqliteReviewStore::open_in_memory().unwrap(),
        );
    }

    fn review(platform: Platform, feedback_id: i64, star: f32) -> Review {
        Review {
            key: ReviewKey {
                platform,
                feedback_id,
            }
            .to_string(),
            platform,
            feedback_id,
            add_time: Local
                .timestamp_millis_opt(1_794_000_000_000 + feedback_id)
                .unwrap(),
            star,
            content: format!("c{feedback_id}"),
            replied: false,
            source: String::new(),
            poi_name: "店".into(),
            user_name: "u".into(),
        }
    }
    fn rules() -> Rules {
        Rules {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
        }
    }
    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn outbox_survives_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("d.db");
        {
            let mut store = SqliteReviewStore::open(&path).unwrap();
            store
                .ingest(
                    &[review(Platform::Meituan, 1, 1.0)],
                    &rules(),
                    &["toast"],
                    IngestMode::Alert,
                    NOW,
                )
                .unwrap();
        }
        let store = SqliteReviewStore::open(&path).unwrap();
        assert_eq!(store.due_outbox(NOW).unwrap().len(), 1);
    }

    /// 旧版建的库：打开时补上 system_outbox 表，旧表里的数据都还在
    #[test]
    fn system_outbox_is_added_to_legacy_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("data.db");
        {
            // 旧版（Task 4 之前）的建表语句，外加一条评价、一条状态
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "PRAGMA journal_mode=WAL;
                     CREATE TABLE IF NOT EXISTS reviews(
                       key TEXT PRIMARY KEY, platform TEXT NOT NULL, feedback_id INTEGER NOT NULL,
                       add_time INTEGER NOT NULL, star REAL NOT NULL, content TEXT NOT NULL,
                       replied INTEGER NOT NULL, source TEXT NOT NULL, poi_name TEXT NOT NULL,
                       user_name TEXT NOT NULL, is_bad INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0,
                       first_seen INTEGER NOT NULL);
                     CREATE INDEX IF NOT EXISTS reviews_time ON reviews(add_time DESC);
                     CREATE TABLE IF NOT EXISTS outbox(
                       id INTEGER PRIMARY KEY AUTOINCREMENT, review_key TEXT NOT NULL, notifier TEXT NOT NULL,
                       status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
                       next_at INTEGER NOT NULL, last_error TEXT,
                       UNIQUE(review_key, notifier));
                     CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL);
                     INSERT INTO reviews(key,platform,feedback_id,add_time,star,content,replied,source,poi_name,user_name,is_bad,read,first_seen)
                       VALUES('dp:7','dp',7,1794000000007,1.0,'难吃',0,'','店','u',1,0,1794000000007);
                     INSERT INTO state(k,v) VALUES('initialized','1');",
                )
                .unwrap();
        }
        let mut store = SqliteReviewStore::open(&path).unwrap();
        let tables: i64 = Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='system_outbox'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1, "补上了 system_outbox 表");
        assert_eq!(
            store.get_review("dp:7").unwrap().unwrap().content,
            "难吃",
            "旧评价还在"
        );
        assert_eq!(
            store.get_state("initialized").unwrap().as_deref(),
            Some("1"),
            "旧状态还在"
        );
        let alert = Alert::system(AlertKind::ApiError, "t", "b");
        let id = store.enqueue_system("toast", &alert, NOW).unwrap();
        assert_eq!(store.due_system_outbox(NOW).unwrap()[0].id, id, "新表能用");
    }

    /// 早先建的 system_outbox 没有入队时间列：打开时补上，旧行按「很早以前入队」算，下次发件时过期
    #[test]
    fn system_outbox_gains_created_at_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("data.db");
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE system_outbox(
                       id INTEGER PRIMARY KEY AUTOINCREMENT, notifier TEXT NOT NULL, kind TEXT NOT NULL,
                       title TEXT NOT NULL, body TEXT NOT NULL,
                       status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
                       next_at INTEGER NOT NULL, last_error TEXT);
                     INSERT INTO system_outbox(notifier, kind, title, body, next_at)
                       VALUES('wecom','login_lost','t','b',0);",
                )
                .unwrap();
        }
        let mut store = SqliteReviewStore::open(&path).unwrap();
        assert_eq!(store.due_system_outbox(NOW).unwrap().len(), 1, "旧行还在");
        let fresh = store
            .enqueue_system("wecom", &Alert::system(AlertKind::ApiError, "t", "b"), NOW)
            .unwrap();
        assert_eq!(store.expire_system_outbox(NOW).unwrap(), 1, "旧行过期");
        let due = store.due_system_outbox(NOW).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, fresh, "新入队的照常发");
        drop(store);
        SqliteReviewStore::open(&path).expect("再次打开不重复加列");
    }

    /// 旧版写下的库：门店缓存、「已提醒掉线」标记、已发送的发件项，新版照读
    #[test]
    fn reads_legacy_state_rows() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("data.db");
        {
            // 旧版（rm-core 的 Store）的建表语句
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "PRAGMA journal_mode=WAL;
                     CREATE TABLE IF NOT EXISTS reviews(
                       key TEXT PRIMARY KEY, platform TEXT NOT NULL, feedback_id INTEGER NOT NULL,
                       add_time INTEGER NOT NULL, star REAL NOT NULL, content TEXT NOT NULL,
                       replied INTEGER NOT NULL, source TEXT NOT NULL, poi_name TEXT NOT NULL,
                       user_name TEXT NOT NULL, is_bad INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0,
                       first_seen INTEGER NOT NULL);
                     CREATE INDEX IF NOT EXISTS reviews_time ON reviews(add_time DESC);
                     CREATE TABLE IF NOT EXISTS outbox(
                       id INTEGER PRIMARY KEY AUTOINCREMENT, review_key TEXT NOT NULL, notifier TEXT NOT NULL,
                       status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
                       next_at INTEGER NOT NULL, last_error TEXT,
                       UNIQUE(review_key, notifier));
                     CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL);
                     INSERT INTO state(k,v) VALUES('pois','[\"10000001\",\"20000002\"]');
                     INSERT INTO state(k,v) VALUES('login_lost_notified','');
                     INSERT INTO outbox(review_key, notifier, status, attempts, next_at)
                       VALUES('mt:1','toast','sent',1,0);",
                )
                .unwrap();
        }
        let store = SqliteReviewStore::open(&path).unwrap();
        assert_eq!(
            store.cached_store_ids().unwrap(),
            [
                StoreId::from("10000001".to_string()),
                StoreId::from("20000002".to_string())
            ]
        );
        assert!(
            store.due_outbox(i64::MAX).unwrap().is_empty(),
            "已发送的不再发"
        );
        assert_eq!(
            store.get_state("login_lost_notified").unwrap().as_deref(),
            Some("")
        );
    }
}
