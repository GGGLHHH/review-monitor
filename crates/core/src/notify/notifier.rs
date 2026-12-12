//! 推送渠道端口。实现：rm-adapters 的 Windows 系统通知、企业微信群机器人、微信公众号模板消息，rm-ffi 里转给安卓的系统通知。
use super::alert::Alert;

pub trait Notifier: Send + Sync {
    /// 渠道 id，和配置里 `notify.enabled`、发件箱的 notifier 列一致
    fn id(&self) -> &'static str;
    fn send(&self, alert: &Alert) -> Result<(), NotifyError>;
}

/// 提醒没送到。reason 是给人看的中文原因，会存进发件箱的 last_error
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// 对方明确拒绝或本机出错（企业微信 errcode≠0、HTTP 非 200、手机没有通知权限、Windows 通知接口出错）。
    /// 发件箱记一次失败，按重试节奏再发（差评提醒一直重试到发出去，系统消息 5 次放弃）
    #[error("{reason}")]
    Rejected { reason: String },
    /// 渠道配置不对（appsecret、模板、机器人地址等），修好之前每条都会失败。发件箱不记失败次数，
    /// 这一轮不再发这个渠道，原因显示在主界面横幅上；修好后积压的提醒自动补发，一条不丢
    #[error("{reason}")]
    Misconfigured { reason: String },
    /// 连不上对方（网络不通、超时）。发件箱不记失败次数，这一轮不再发这个渠道，留到下一轮
    #[error("{reason}")]
    Unreachable { reason: String },
}
