//! 评价来源端口：轮询向经营宝要的数据（登录状态、门店、评价列表），按业务形状提问和回答。
//!
//! 怎么拼请求、发 HTTP、解析 JSON、判断「没登录」都是适配器的事；Poller 只认这里的类型。
use super::cookie_update::CookieUpdate;
use super::credentials::Credentials;
use super::store_id::StoreId;
use crate::reviews::{Platform, Review, TimeRange};

/// 请求编号：回音按它对上请求，对不上的（过期的）丢掉
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(pub u64);

/// 轮询要的数据
#[derive(Debug, Clone, PartialEq)]
pub enum SourceRequest {
    /// 登录还在不在
    CheckLogin,
    /// 账号下有哪些门店
    ListStores,
    /// 一家门店在一个平台上、发布时间落在 window 里的评价，第 page 页（从 1 开始，按时间倒序）
    ListReviews {
        platform: Platform,
        store: StoreId,
        window: TimeRange,
        page: u32,
    },
}

/// 一个请求的回音
#[derive(Debug, Clone, PartialEq)]
pub struct SourceReply {
    pub id: RequestId,
    pub outcome: Result<SourceData, SourceError>,
    /// 这次响应续发的 cookie（成败都可能有），Poller 据此更新保存的凭据
    pub cookie_updates: Vec<CookieUpdate>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SourceData {
    LoggedIn,
    LoggedOut,
    Stores(Vec<StoreId>),
    Reviews(ReviewPage),
}

/// 评价列表的一页
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewPage {
    /// 时间窗里一共多少条（翻页按它算）
    pub total: u32,
    pub reviews: Vec<Review>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SourceError {
    #[error("登录已失效")]
    LoginLost,
    #[error("经营宝没有响应（超时）")]
    Timeout,
    #[error("连不上经营宝（网络错误）")]
    Network,
    /// 回了响应但不是要的数据；detail 是给人看的原因，不带平台名
    #[error("{detail}")]
    Unexpected {
        reason: UnexpectedReason,
        detail: String,
    },
}

/// [`SourceError::Unexpected`] 的大类：失败计数和「连续失败」提醒按它分开记
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnexpectedReason {
    /// 经营宝直接报错、拒绝了这次请求（服务出错、限流之类），没给数据
    Status,
    /// 给了回复，但内容看不懂（接口改版、返回的不是评价）
    Shape,
}

impl UnexpectedReason {
    /// 拼 state 键 `apierr:*` 用的名字（与旧版存的键一致）
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            UnexpectedReason::Status => "http",
            UnexpectedReason::Shape => "shape",
        }
    }
}

/// 评价来源。轮询在主线程上跑，所以 submit 必须立即返回，结果稍后从 drain 取
pub trait ReviewSource: Send {
    /// 立即返回；结果稍后从 drain 取。credentials 是这次请求要带的登录凭据
    fn submit(&self, id: RequestId, request: SourceRequest, credentials: &Credentials);
    /// 已经回来的结果（不阻塞）
    fn drain(&self) -> Vec<SourceReply>;
}
