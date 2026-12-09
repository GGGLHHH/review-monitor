//! 推送渠道的接口。
use super::alert::Alert;

pub trait Notifier: Send + Sync {
    fn id(&self) -> &'static str;
    fn send(&self, alert: &Alert) -> anyhow::Result<()>;
}
