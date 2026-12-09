//! 推送渠道端口。实现：rm-adapters 的 Windows 系统通知、企业微信群机器人，rm-ffi 里转给安卓的系统通知。
use super::alert::Alert;

pub trait Notifier: Send + Sync {
    /// 渠道 id，和配置里 `notify.enabled`、发件箱的 notifier 列一致
    fn id(&self) -> &'static str;
    fn send(&self, alert: &Alert) -> Result<(), NotifyError>;
}

/// 提醒没送到。reason 是给人看的中文原因，会存进发件箱的 last_error
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// 对方明确拒绝（企业微信 errcode≠0、HTTP 非 200、手机没有通知权限）
    #[error("{reason}")]
    Rejected { reason: String },
    /// 没送到（网络、超时、系统接口出错）
    #[error("{reason}")]
    Unreachable { reason: String },
}
