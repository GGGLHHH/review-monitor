//! 推送抽象层。新增渠道 = 新写一个 `impl Notifier`，在 config::KNOWN_NOTIFIERS 和 `Dispatcher::build` 里登记。
mod after_failure;
mod alert;
mod dispatcher;
mod notifier;
#[cfg(windows)]
pub mod toast_notifier;

pub use after_failure::{AfterFailure, MAX_ATTEMPTS};
pub use alert::{Alert, AlertKind};
pub use dispatcher::{Dispatcher, FlushReport};
pub use notifier::Notifier;
#[cfg(windows)]
pub use toast_notifier::ToastNotifier;
