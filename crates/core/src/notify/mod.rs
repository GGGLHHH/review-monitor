//! 推送：提醒内容、渠道端口、发件箱分发。
//!
//! 新增渠道 = 在 rm-adapters 里新写一个 `impl Notifier`，在 [`KNOWN_NOTIFIERS`](crate::config::KNOWN_NOTIFIERS)
//! 和组合根的渠道工厂（app 的 `channels::build_dispatcher`）里登记。
mod after_failure;
mod alert;
mod dispatcher;
mod notifier;

pub use after_failure::{AfterFailure, MAX_ATTEMPTS};
pub use alert::{Alert, AlertKind};
pub use dispatcher::{Dispatcher, FlushReport};
pub use notifier::{Notifier, NotifyError};
