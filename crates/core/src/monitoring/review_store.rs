//! 评价存储端口：评价表（去重）、推送发件箱和系统消息发件箱（重试）、状态键值。
use super::store_id::StoreId;
use crate::notify::Alert;
use crate::reviews::{Review, Rules};
use chrono::{DateTime, Local};
use std::error::Error;
use std::str::FromStr;

/// 评价存到哪里。实现：[`InMemoryReviewStore`](super::InMemoryReviewStore)、rm-adapters 的 SQLite 版。
///
/// 行为由 [`review_store_contract`](super::review_store_contract) 里的检查约定。
pub trait ReviewStore: Send {
    /// 入库；返回本次**新出现**的差评。[`IngestMode::Baseline`] 时只入库、不进发件箱。
    /// 已存在的评价刷新星级、内容、是否已回复，并按当前规则重新判定差评（顾客可能改了评分）；
    /// 它变成差评时不在这里进发件箱，由 [`enqueue_alertable`](Self::enqueue_alertable) 按「可提醒」统一补。
    fn ingest(
        &mut self,
        reviews: &[Review],
        rules: &Rules,
        notifiers: &[&str],
        mode: IngestMode,
        now_ms: i64,
    ) -> Result<Vec<Review>, StoreError>;

    fn get_review(&self, key: &str) -> Result<Option<Review>, StoreError>;

    /// 最新的评价（按发布时间倒序）
    fn recent(&self, limit: u32, filter: ReviewFilter) -> Result<Vec<StoredReview>, StoreError>;

    fn unread_bad_count(&self) -> Result<u32, StoreError>;

    fn mark_read(&mut self, key: &str) -> Result<(), StoreError>;

    fn mark_unread(&mut self, key: &str) -> Result<(), StoreError>;

    fn mark_all_read(&mut self) -> Result<(), StoreError>;

    /// 阈值改了以后重新标记差评（不补发通知）
    fn reclassify(&mut self, rules: &Rules) -> Result<(), StoreError>;

    /// 把当前仍算差评、且可提醒（首次基线评价除外）的评价，给这些渠道补进发件箱：
    /// 已在发件箱里的（待发、已发、放弃）不重复。这样「出现在列表里的差评」和「会推送的」
    /// 用同一套判断——改了阈值、开了新渠道以后，每轮靠它把两者对齐。返回这次新补了几条。
    fn enqueue_alertable(&mut self, notifiers: &[&str], now_ms: i64) -> Result<u32, StoreError>;

    /// 到时间该发的发件项（按入队顺序）
    fn due_outbox(&self, now_ms: i64) -> Result<Vec<OutboxItem>, StoreError>;

    fn mark_sent(&mut self, id: i64) -> Result<(), StoreError>;

    /// 记一次失败，按 [`AfterFailure`](crate::notify::AfterFailure) 排下一次或放弃
    fn mark_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError>;

    fn outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError>;

    /// 系统消息（掉线、恢复、接口异常）给一个渠道入队：待发、0 次、现在就可以发，记下入队时间。返回发件项 id。
    ///
    /// 同一渠道还没发出的、被它顶掉的那类消息（[`AlertKind::supersedes`](crate::notify::AlertKind::supersedes)）
    /// 标成 [`OutboxState::Superseded`]，不再发
    fn enqueue_system(
        &mut self,
        notifier: &str,
        alert: &Alert,
        now_ms: i64,
    ) -> Result<i64, StoreError>;

    /// 到时间该发的系统消息（按 id 升序）。提醒只存了类型、标题、正文，取回的是 [`Alert::system`]
    fn due_system_outbox(&self, now_ms: i64) -> Result<Vec<SystemOutboxItem>, StoreError>;

    fn mark_system_sent(&mut self, id: i64) -> Result<(), StoreError>;

    /// 规则同 [`mark_failed`](Self::mark_failed)
    fn mark_system_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError>;

    fn system_outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError>;

    /// 入队时间早于 `created_before_ms` 还没发出的系统消息标成 [`OutboxState::Expired`]，不再发。返回标了几条
    fn expire_system_outbox(&mut self, created_before_ms: i64) -> Result<u32, StoreError>;

    /// 放弃发送的条数（界面上提示）：评价发件箱和系统消息发件箱合计。作废、过期的不算
    fn gave_up_count(&self) -> Result<u32, StoreError>;

    /// 上次取到的门店；没有、空串、读不懂都返回空
    fn cached_store_ids(&self) -> Result<Vec<StoreId>, StoreError>;

    /// 空切片 = 清掉缓存
    fn set_cached_store_ids(&mut self, ids: &[StoreId]) -> Result<(), StoreError>;

    fn get_state(&self, key: &str) -> Result<Option<String>, StoreError>;

    fn set_state(&mut self, key: &str, value: &str) -> Result<(), StoreError>;
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("评价数据库读写失败")]
    Backend {
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    #[error("发件项 {id} 不存在")]
    OutboxItemMissing { id: i64 },
}

/// 新出现的差评要不要进发件箱
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestMode {
    /// 进发件箱，稍后推送
    Alert,
    /// 只入库、不提醒（首次检查时把已有评价当基线）
    Baseline,
}

/// [`ReviewStore::recent`] 取哪些评价
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewFilter {
    All,
    BadOnly,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredReview {
    pub review: Review,
    pub is_bad: bool,
    pub read: bool,
    pub first_seen: DateTime<Local>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutboxItem {
    pub id: i64,
    pub review_key: String,
    pub notifier: String,
    pub attempts: u32,
}

/// 系统消息发件箱里的一项
#[derive(Debug, Clone, PartialEq)]
pub struct SystemOutboxItem {
    pub id: i64,
    pub notifier: String,
    pub alert: Alert,
    pub attempts: u32,
}

/// 发件箱里一项的发送状态
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxStatus {
    pub state: OutboxState,
    pub attempts: u32,
    /// 下一次可以发的时间（毫秒）
    pub next_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    /// 等着发（包括失败后等重试）
    Pending,
    Sent,
    /// 失败太多次，放弃了
    GaveUp,
    /// 系统消息：还没发出就被相反的消息顶掉（掉线 ↔ 已恢复），不再发
    Superseded,
    /// 系统消息：太久没发出去，内容已经过时，不再发
    Expired,
}

impl OutboxState {
    /// 库里存的文本：`pending` / `sent` / `gave_up` / `superseded` / `expired`
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sent => "sent",
            Self::GaveUp => "gave_up",
            Self::Superseded => "superseded",
            Self::Expired => "expired",
        }
    }
}

impl FromStr for OutboxState {
    type Err = UnknownOutboxState;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "pending" => Ok(Self::Pending),
            "sent" => Ok(Self::Sent),
            "gave_up" => Ok(Self::GaveUp),
            "superseded" => Ok(Self::Superseded),
            "expired" => Ok(Self::Expired),
            other => Err(UnknownOutboxState {
                text: other.to_string(),
            }),
        }
    }
}

/// 库里的发件状态不是 [`OutboxState::as_str`] 给出的文本之一
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("不认识的发件状态 {text:?}")]
pub struct UnknownOutboxState {
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_state_text_roundtrip() {
        for state in [
            OutboxState::Pending,
            OutboxState::Sent,
            OutboxState::GaveUp,
            OutboxState::Superseded,
            OutboxState::Expired,
        ] {
            let parsed: OutboxState = state.as_str().parse().unwrap();
            assert_eq!(parsed, state);
        }
        let unknown: Result<OutboxState, _> = "lost".parse();
        assert_eq!(
            unknown,
            Err(UnknownOutboxState {
                text: "lost".into()
            })
        );
    }
}
