//! 推送渠道工厂：按配置里启用的 id 造出渠道（它要认识适配器，所以在组合根里）。
use rm_adapters::WindowsToastNotifier;
use rm_core::config::Config;
use rm_core::notify::{Dispatcher, Notifier};

/// 按 `notify.enabled` 造渠道；不认识的 id 记一条警告后忽略
pub fn build_dispatcher(config: &Config) -> Dispatcher {
    let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
    for id in &config.notify.enabled {
        match id.as_str() {
            "toast" => notifiers.push(Box::new(WindowsToastNotifier::default())),
            other => tracing::warn!("未知推送渠道 {other}，已忽略"),
        }
    }
    Dispatcher::new(notifiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_follows_config() {
        let mut config = Config::default();
        config.notify.enabled = vec!["toast".into()];
        assert_eq!(build_dispatcher(&config).ids(), ["toast"]);
        config.notify.enabled = vec![];
        assert!(build_dispatcher(&config).ids().is_empty());
    }
}
