//! 推送渠道工厂：按配置里启用的 id 造出渠道（它要认识适配器，所以在组合根里）。
use rm_adapters::{WeComNotifier, WindowsToastNotifier};
use rm_core::config::Config;
use rm_core::notify::{Dispatcher, MessageTemplate, Notifier, WebhookUrl};

/// [`build_channels`] 的结果：分发器，加上配置里开了却没能加上的渠道
pub struct Channels {
    pub dispatcher: Dispatcher,
    /// 有值时要在主界面顶部横幅提示
    pub warning: Option<ChannelWarning>,
}

/// 开了却没能加上的渠道
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelWarning {
    /// 企业微信开着，机器人地址读不出来（没填过、换了 Windows 用户解不开、数据损坏）
    WeComWebhookUnreadable,
}

impl ChannelWarning {
    /// 横幅文字
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::WeComWebhookUnreadable => {
                "企业微信群提醒已开启，但机器人地址读不出来，请到设置里重新粘贴后保存。"
            }
        }
    }
}

/// 按 `notify.enabled` 造渠道（不认识的 id 记一条警告后忽略），再看 `[notify.wecom]` 的开关加企业微信。
/// 开了企业微信却没有机器人地址（没填过、解不开）就跳过它、在 warning 里报出来，别的渠道照常
pub fn build_channels(config: &Config, webhook: Option<&WebhookUrl>) -> Channels {
    let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
    let mut warning = None;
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
            warning = Some(ChannelWarning::WeComWebhookUnreadable);
        }
    }
    Channels {
        dispatcher: Dispatcher::new(notifiers),
        warning,
    }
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
        assert_eq!(build_channels(&config, None).dispatcher.ids(), ["toast"]);
        config.notify.enabled = vec![];
        assert!(build_channels(&config, None).dispatcher.ids().is_empty());
    }

    #[test]
    fn adds_wecom_when_enabled() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        let channels = build_channels(&config, Some(&webhook()));
        assert_eq!(channels.dispatcher.ids(), ["toast", "wecom"]);
        assert_eq!(channels.warning, None);
    }

    #[test]
    fn skips_wecom_without_webhook() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(build_channels(&config, None).dispatcher.ids(), ["toast"]);
    }

    #[test]
    fn reports_wecom_without_webhook() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(
            build_channels(&config, None).warning,
            Some(ChannelWarning::WeComWebhookUnreadable),
            "开着却读不到地址要报出来"
        );
        config.notify.wecom.enabled = false;
        assert_eq!(build_channels(&config, None).warning, None, "没开就不报");
    }

    #[test]
    fn wecom_off_means_no_channel() {
        let config = Config::default();
        assert_eq!(
            build_channels(&config, Some(&webhook())).dispatcher.ids(),
            ["toast"]
        );
    }
}
