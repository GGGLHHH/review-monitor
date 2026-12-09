//! 评价页端口：按网页版的筛选查一页评价、回复评价。
//!
//! 和轮询用的 [`ReviewSource`](crate::monitoring::ReviewSource) 不同，这里是阻塞调用：
//! 只有安卓的评价页用，调用方自己在后台线程里调。
use super::feedback::Feedback;
use super::feedback_query::FeedbackQuery;
use super::reply_content::ReplyContent;
use crate::monitoring::{CookieUpdate, Credentials, SourceError, StoreId};
use crate::reviews::ReviewKey;

/// 评价页的一页评价
#[derive(Debug, Clone, PartialEq)]
pub struct FeedbackPage {
    pub total: u32,
    pub items: Vec<Feedback>,
}

/// 评价页请求的结果，连同这次响应续发的 cookie（成败都要交给 Poller 保存）
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleReply<T, E> {
    pub outcome: Result<T, E>,
    pub cookie_updates: Vec<CookieUpdate>,
}

/// 回复没成功
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReplyError {
    /// 没发出去或没登录（同评价来源的错误）
    #[error(transparent)]
    Source(SourceError),
    /// 经营宝收到了但不让回（敏感词等），message 是给用户看的原因
    #[error("{message}")]
    Rejected { message: String },
}

pub trait MerchantConsole: Send + Sync {
    /// 阻塞到接口返回（最长 15 秒），在后台线程里调
    fn query_feedback(
        &self,
        query: &FeedbackQuery,
        store: &StoreId,
        credentials: &Credentials,
    ) -> ConsoleReply<FeedbackPage, SourceError>;

    /// 回复一条评价（写操作，公开可见）。阻塞到接口返回（最长 15 秒），在后台线程里调
    fn reply(
        &self,
        key: ReviewKey,
        content: &ReplyContent,
        credentials: &Credentials,
    ) -> ConsoleReply<(), ReplyError>;
}
