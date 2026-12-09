//! 监控：轮询用例 Poller、调度、登录状态与凭据；评价来源、评价存储两个端口及其内存实现。
mod credentials;
mod in_memory_review_source;
mod in_memory_review_store;
mod login;
mod poller;
mod review_source;
mod review_store;
#[cfg(any(test, feature = "contract-tests"))]
pub mod review_store_contract;
mod schedule;
mod store_id;

pub use credentials::{CookieUpdate, Credentials, SESSION_COOKIE};
pub use in_memory_review_source::{InMemoryReviewSource, SubmittedRequest};
pub use in_memory_review_store::InMemoryReviewStore;
pub use login::Login;
pub use poller::{PAGE_SIZE, Poller, Status};
pub use review_source::{
    RequestId, ReviewPage, ReviewSource, SourceData, SourceError, SourceReply, SourceRequest,
    UnexpectedReason,
};
pub use review_store::{
    IngestMode, OutboxItem, OutboxState, OutboxStatus, ReviewFilter, ReviewStore, StoreError,
    StoredReview, UnknownOutboxState,
};
pub use store_id::StoreId;
