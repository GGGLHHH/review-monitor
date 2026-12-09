//! rm-core 端口的实现：凡是碰外部系统（数据库、网络、操作系统）的代码都在这里。
#[cfg(windows)]
mod dpapi;
mod http_log;
pub mod meituan;
pub mod sqlite_review_store;
mod sqlite_secret_store;
mod toml_config_store;
mod wechat_mp_notifier;
mod wecom_notifier;
#[cfg(windows)]
pub mod windows_toast_notifier;

pub use http_log::quiet_http_log;
pub use sqlite_review_store::SqliteReviewStore;
pub use sqlite_secret_store::{SecretSealing, SqliteSecretStore};
pub use toml_config_store::TomlConfigStore;
pub use wechat_mp_notifier::WeChatMpNotifier;
pub use wecom_notifier::WeComNotifier;
#[cfg(windows)]
pub use windows_toast_notifier::WindowsToastNotifier;
