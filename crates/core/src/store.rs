//! SQLite：评价表（去重）+ 推送发件箱（重试）+ 状态键值。
use crate::platform::Platform;
use crate::review::Review;
use crate::rules::Rules;
use anyhow::Result;
use chrono::{DateTime, Local, TimeZone};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;

/// 失败后下一次重试的等待（分钟），第 5 次失败即放弃
const RETRY_MINUTES: [i64; 4] = [1, 5, 15, 15];
pub const MAX_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct OutboxItem {
    pub id: i64,
    pub review_key: String,
    pub notifier: String,
    pub attempts: u32,
}

/// 发件箱里一项的发送状态
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxStatus {
    /// pending / sent / gave_up
    pub status: String,
    pub attempts: u32,
    /// 下一次可以发的时间（毫秒）
    pub next_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredReview {
    pub review: Review,
    pub is_bad: bool,
    pub read: bool,
    pub first_seen: DateTime<Local>,
}

/// 新出现的差评要不要进发件箱
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestMode {
    /// 进发件箱，稍后推送
    Alert,
    /// 只入库、不提醒（首次检查时把已有评价当基线）
    Baseline,
}

/// [`Store::recent`] 取哪些评价
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewFilter {
    All,
    BadOnly,
}

pub struct Store {
    connection: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(connection: Connection) -> Result<Self> {
        connection.execute_batch(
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
             CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL);",
        )?;
        Ok(Self { connection })
    }

    /// 入库；返回本次**新出现**的差评。[`IngestMode::Baseline`] 时只入库、不进发件箱。
    /// 已存在的评价只刷新「是否已回复」。
    pub fn ingest(
        &mut self,
        reviews: &[Review],
        rules: &Rules,
        notifiers: &[&str],
        mode: IngestMode,
        now_ms: i64,
    ) -> Result<Vec<Review>> {
        let transaction = self.connection.transaction()?;
        let mut fresh = Vec::new();
        for review in reviews {
            let bad = rules.is_bad(review);
            let inserted = transaction.execute(
                "INSERT OR IGNORE INTO reviews(key,platform,feedback_id,add_time,star,content,replied,source,poi_name,user_name,is_bad,first_seen)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![review.key, review.platform.key_prefix(), review.feedback_id, review.add_time.timestamp_millis(),
                        review.star, review.content, review.replied, review.source, review.poi_name, review.user_name,
                        bad, now_ms],
            )?;
            if inserted == 0 {
                transaction.execute(
                    "UPDATE reviews SET replied=?2 WHERE key=?1",
                    params![review.key, review.replied],
                )?;
                continue;
            }
            if bad {
                if mode == IngestMode::Alert {
                    for notifier in notifiers {
                        transaction.execute(
                            "INSERT OR IGNORE INTO outbox(review_key, notifier, next_at) VALUES(?1,?2,?3)",
                            params![review.key, notifier, now_ms],
                        )?;
                    }
                }
                fresh.push(review.clone());
            }
        }
        transaction.commit()?;
        Ok(fresh)
    }

    pub fn due_outbox(&self, now_ms: i64) -> Result<Vec<OutboxItem>> {
        let mut statement = self.connection.prepare(
            "SELECT id, review_key, notifier, attempts FROM outbox WHERE status='pending' AND next_at<=?1 ORDER BY id",
        )?;
        let rows = statement.query_map([now_ms], |row| {
            Ok(OutboxItem {
                id: row.get(0)?,
                review_key: row.get(1)?,
                notifier: row.get(2)?,
                attempts: row.get(3)?,
            })
        })?;
        let items: rusqlite::Result<Vec<OutboxItem>> = rows.collect();
        Ok(items?)
    }

    pub fn mark_sent(&self, id: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE outbox SET status='sent', attempts=attempts+1, last_error=NULL WHERE id=?1",
            [id],
        )?;
        Ok(())
    }

    /// 记一次失败：按 1/5/15/15 分钟排下一次，第 5 次失败标记 gave_up
    pub fn mark_failed(&self, id: i64, now_ms: i64, error: &str) -> Result<()> {
        let attempts: u32 =
            self.connection
                .query_row("SELECT attempts FROM outbox WHERE id=?1", [id], |row| {
                    row.get(0)
                })?;
        let attempts = attempts + 1;
        if attempts >= MAX_ATTEMPTS {
            self.connection.execute(
                "UPDATE outbox SET status='gave_up', attempts=?2, last_error=?3 WHERE id=?1",
                params![id, attempts, error],
            )?;
        } else {
            let next_at = now_ms + RETRY_MINUTES[(attempts - 1) as usize] * 60_000;
            self.connection.execute(
                "UPDATE outbox SET attempts=?2, next_at=?3, last_error=?4 WHERE id=?1",
                params![id, attempts, next_at, error],
            )?;
        }
        Ok(())
    }

    pub fn outbox_status(&self, id: i64) -> Result<OutboxStatus> {
        Ok(self.connection.query_row(
            "SELECT status, attempts, next_at FROM outbox WHERE id=?1",
            [id],
            |row| {
                Ok(OutboxStatus {
                    status: row.get(0)?,
                    attempts: row.get(1)?,
                    next_at_ms: row.get(2)?,
                })
            },
        )?)
    }

    /// 放弃发送的条数（界面上提示）
    pub fn gave_up_count(&self) -> Result<u32> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM outbox WHERE status='gave_up'",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn get_review(&self, key: &str) -> Result<Option<Review>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM reviews WHERE key=?1"),
                [key],
                row_to_stored,
            )
            .optional()?
            .map(|stored| stored.review))
    }

    /// 最新的评价（按发布时间倒序）
    pub fn recent(&self, limit: u32, filter: ReviewFilter) -> Result<Vec<StoredReview>> {
        let condition = match filter {
            ReviewFilter::All => "",
            ReviewFilter::BadOnly => "WHERE is_bad=1",
        };
        let sql =
            format!("SELECT {COLUMNS} FROM reviews {condition} ORDER BY add_time DESC LIMIT ?1");
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map([limit], row_to_stored)?;
        let reviews: rusqlite::Result<Vec<StoredReview>> = rows.collect();
        Ok(reviews?)
    }

    pub fn unread_bad_count(&self) -> Result<u32> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM reviews WHERE is_bad=1 AND read=0",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn mark_read(&self, key: &str) -> Result<()> {
        self.connection
            .execute("UPDATE reviews SET read=1 WHERE key=?1", [key])?;
        Ok(())
    }

    pub fn mark_unread(&self, key: &str) -> Result<()> {
        self.connection
            .execute("UPDATE reviews SET read=0 WHERE key=?1", [key])?;
        Ok(())
    }

    pub fn mark_all_read(&self) -> Result<()> {
        self.connection
            .execute("UPDATE reviews SET read=1 WHERE read=0", [])?;
        Ok(())
    }

    /// 阈值改了以后重新标记 is_bad（不补发通知）
    pub fn reclassify(&mut self, rules: &Rules) -> Result<()> {
        let all = self.recent(u32::MAX, ReviewFilter::All)?;
        let transaction = self.connection.transaction()?;
        for stored in all {
            transaction.execute(
                "UPDATE reviews SET is_bad=?2 WHERE key=?1",
                params![stored.review.key, rules.is_bad(&stored.review)],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn get_state(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row("SELECT v FROM state WHERE k=?1", [key], |row| row.get(0))
            .optional()?)
    }

    pub fn set_state(&self, key: &str, value: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO state(k,v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v",
            [key, value],
        )?;
        Ok(())
    }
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
    use crate::review_key::ReviewKey;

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
    fn dedupe_same_key_twice() {
        let mut store = Store::open_in_memory().unwrap();
        let batch = [
            review(Platform::Meituan, 1, 1.0),
            review(Platform::Meituan, 2, 5.0),
        ];
        assert_eq!(
            store
                .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
                .unwrap()
                .len(),
            1,
            "只有差评算新差评"
        );
        assert!(
            store
                .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
                .unwrap()
                .is_empty()
        );
        assert_eq!(store.due_outbox(NOW).unwrap().len(), 1);
        assert_eq!(store.recent(10, ReviewFilter::All).unwrap().len(), 2);
    }

    #[test]
    fn same_id_different_platform_is_distinct() {
        let mut store = Store::open_in_memory().unwrap();
        let batch = [
            review(Platform::Meituan, 7, 1.0),
            review(Platform::Dianping, 7, 1.0),
        ];
        assert_eq!(
            store
                .ingest(&batch, &rules(), &["toast"], IngestMode::Alert, NOW)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn mark_read_unread_toggles_and_counts() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .ingest(
                &[
                    review(Platform::Dianping, 1, 1.0),
                    review(Platform::Dianping, 2, 2.0),
                ],
                &rules(),
                &["toast"],
                IngestMode::Alert,
                NOW,
            )
            .unwrap();
        assert_eq!(store.unread_bad_count().unwrap(), 2);
        store.mark_read("dp:1").unwrap();
        assert_eq!(store.unread_bad_count().unwrap(), 1);
        let read_of = |store: &Store, key: &str| {
            store
                .recent(10, ReviewFilter::BadOnly)
                .unwrap()
                .into_iter()
                .find(|stored| stored.review.key == key)
                .unwrap()
                .read
        };
        assert!(read_of(&store, "dp:1"));
        store.mark_unread("dp:1").unwrap();
        assert!(!read_of(&store, "dp:1"));
        assert_eq!(store.unread_bad_count().unwrap(), 2);
    }

    #[test]
    fn baseline_no_outbox() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .ingest(
                &[review(Platform::Dianping, 1, 1.0)],
                &rules(),
                &["toast"],
                IngestMode::Baseline,
                NOW,
            )
            .unwrap();
        assert!(store.due_outbox(NOW).unwrap().is_empty());
        assert_eq!(store.recent(10, ReviewFilter::BadOnly).unwrap().len(), 1);
    }

    #[test]
    fn outbox_retry_schedule() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .ingest(
                &[review(Platform::Meituan, 1, 1.0)],
                &rules(),
                &["toast"],
                IngestMode::Alert,
                NOW,
            )
            .unwrap();
        let id = store.due_outbox(NOW).unwrap()[0].id;
        let mut time = NOW;
        for (i, wait) in [1i64, 5, 15, 15].iter().enumerate() {
            store.mark_failed(id, time, "boom").unwrap();
            let status = store.outbox_status(id).unwrap();
            assert_eq!(
                (status.status.as_str(), status.attempts),
                ("pending", i as u32 + 1)
            );
            assert_eq!(status.next_at_ms, time + wait * 60_000);
            assert!(
                store.due_outbox(status.next_at_ms - 1).unwrap().is_empty(),
                "未到时间不取"
            );
            time = status.next_at_ms;
        }
        store.mark_failed(id, time, "boom").unwrap();
        assert_eq!(store.outbox_status(id).unwrap().status, "gave_up");
        assert!(store.due_outbox(i64::MAX).unwrap().is_empty());
        assert_eq!(store.gave_up_count().unwrap(), 1);
    }

    #[test]
    fn outbox_survives_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("d.db");
        {
            let mut store = Store::open(&path).unwrap();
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
        let store = Store::open(&path).unwrap();
        assert_eq!(store.due_outbox(NOW).unwrap().len(), 1);
    }

    #[test]
    fn multi_notifier_rows() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .ingest(
                &[review(Platform::Meituan, 1, 1.0)],
                &rules(),
                &["toast", "x"],
                IngestMode::Alert,
                NOW,
            )
            .unwrap();
        let due = store.due_outbox(NOW).unwrap();
        assert_eq!(due.len(), 2);
        store.mark_sent(due[0].id).unwrap();
        assert_eq!(store.due_outbox(NOW).unwrap().len(), 1);
    }

    #[test]
    fn existing_review_updates_replied_and_read() {
        let mut store = Store::open_in_memory().unwrap();
        let mut first = review(Platform::Meituan, 1, 1.0);
        store
            .ingest(&[first.clone()], &rules(), &[], IngestMode::Alert, NOW)
            .unwrap();
        first.replied = true;
        store
            .ingest(&[first.clone()], &rules(), &[], IngestMode::Alert, NOW)
            .unwrap();
        assert!(store.get_review(&first.key).unwrap().unwrap().replied);
        assert_eq!(store.unread_bad_count().unwrap(), 1);
        store.mark_read(&first.key).unwrap();
        assert_eq!(store.unread_bad_count().unwrap(), 0);
    }

    #[test]
    fn state_kv() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.get_state("a").unwrap(), None);
        store.set_state("a", "1").unwrap();
        store.set_state("a", "2").unwrap();
        assert_eq!(store.get_state("a").unwrap().as_deref(), Some("2"));
    }
}
