//! 推送渠道工厂：按配置里启用的 id 造出渠道（它要认识适配器，所以在组合根里）。
use rm_adapters::{WeComNotifier, WindowsToastNotifier};
use rm_core::config::Config;
use rm_core::notify::{Dispatcher, MessageTemplate, Notifier, WebhookUrl};

/// 按 `notify.enabled` 造渠道（不认识的 id 记一条警告后忽略），再看 `[notify.wecom]` 的开关加企业微信。
/// 开了企业微信却没有机器人地址（没填过、解不开）就跳过它，别的渠道照常
pub fn build_dispatcher(config: &Config, webhook: Option<&WebhookUrl>) -> Dispatcher {
    let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
    for id in &config.notify.enabled {
        match id.as_str() {
            "toast" => notifiers.push(Box::new(WindowsToastNotifier::default())),
            other => tracing::warn!("未知推送渠道 {other}，已忽略"),
        }
    }
    let wecom = &config.notify.wecom;
    if wecom.enabled {
        if let Some(webhook) = webhook {
            // 配置读进来时校验过，解析不了只会是程序写错，退回默认模板
            let template: MessageTemplate = wecom.template.parse().unwrap_or_default();
            notifiers.push(Box::new(WeComNotifier::new(
                webhook,
                wecom.mention_mobiles.clone(),
                template,
            )));
        } else {
            tracing::warn!("企业微信群提醒已开启，但没有可用的机器人地址，已跳过");
        }
    }
    Dispatcher::new(notifiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::notify::{WEBHOOK_PREFIX, WebhookUrl};

    fn webhook() -> WebhookUrl {
        format!("{WEBHOOK_PREFIX}abcd-1234").parse().unwrap()
    }

    #[test]
    fn toast_follows_config() {
        let mut config = Config::default();
        config.notify.enabled = vec!["toast".into()];
        assert_eq!(build_dispatcher(&config, None).ids(), ["toast"]);
        config.notify.enabled = vec![];
        assert!(build_dispatcher(&config, None).ids().is_empty());
    }

    #[test]
    fn adds_wecom_when_enabled() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(
            build_dispatcher(&config, Some(&webhook())).ids(),
            ["toast", "wecom"]
        );
    }

    #[test]
    fn skips_wecom_without_webhook() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(build_dispatcher(&config, None).ids(), ["toast"]);
    }

    #[test]
    fn wecom_off_means_no_channel() {
        let config = Config::default();
        assert_eq!(build_dispatcher(&config, Some(&webhook())).ids(), ["toast"]);
    }
}
