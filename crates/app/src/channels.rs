//! 推送渠道工厂：按配置里启用的 id 造出渠道（它要认识适配器，所以在组合根里）。
use rm_adapters::{WeChatMpNotifier, WeComNotifier, WindowsToastNotifier};
use rm_core::config::Config;
use rm_core::notify::{Dispatcher, MessageTemplate, Notifier, WeChatMpSecret, WebhookUrl};

/// [`build_channels`] 的结果：分发器，加上配置里开了却没能加上的渠道
pub struct Channels {
    pub dispatcher: Dispatcher,
    /// 不空时要在主界面顶部横幅提示
    pub warnings: Vec<ChannelWarning>,
}

/// 已保存、正在用的渠道凭据（从密钥保管里读出来的）
#[derive(Debug, Clone, Default)]
pub struct SavedSecrets {
    /// 企业微信群机器人地址
    pub webhook: Option<WebhookUrl>,
    /// 微信公众号（测试号）的 appsecret
    pub wechat_mp_secret: Option<WeChatMpSecret>,
}

/// 开了却没能加上的渠道
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelWarning {
    /// 企业微信开着，机器人地址读不出来（没填过、换了 Windows 用户解不开、数据损坏）
    WeComWebhookUnreadable,
    /// 微信公众号开着，appsecret 读不出来（同上）
    WeChatMpSecretUnreadable,
    /// 微信公众号开着，但没有人打开「接收提醒」
    NoWeChatMpReceivers,
}

impl ChannelWarning {
    /// 横幅文字
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::WeComWebhookUnreadable => {
                "企业微信群提醒已开启，但机器人地址读不出来，请到设置里重新粘贴后保存。"
            }
            Self::WeChatMpSecretUnreadable => {
                "微信公众号提醒已开启，但 appsecret 读不出来，请到设置里重新填写后保存。"
            }
            Self::NoWeChatMpReceivers => {
                "微信公众号提醒已开启，但没有人打开「接收提醒」，暂不推送微信；有人打开后会补推列表里的差评。"
            }
        }
    }
}

/// 渠道 id 给人看的名字（横幅提示用）
#[must_use]
pub fn channel_label(id: &str) -> &'static str {
    match id {
        "toast" => "Windows 通知",
        WeComNotifier::ID => "企业微信群",
        WeChatMpNotifier::ID => "微信公众号",
        _ => "推送",
    }
}

/// 按 `notify.enabled` 造渠道（不认识的 id 记一条警告后忽略），再看 `[notify.wecom]`、`[notify.wechat_mp]` 的开关
/// 加企业微信、微信公众号。开着却没有凭据（没填过、解不开）就跳过它、在 warnings 里报出来，别的渠道照常
pub fn build_channels(config: &Config, secrets: &SavedSecrets) -> Channels {
    let mut notifiers: Vec<Box<dyn Notifier>> = Vec::new();
    let mut warnings = Vec::new();
    for id in &config.notify.enabled {
        match id.as_str() {
            "toast" => notifiers.push(Box::new(WindowsToastNotifier::default())),
            other => tracing::warn!("未知推送渠道 {other}，已忽略"),
        }
    }
    let wecom = &config.notify.wecom;
    if wecom.enabled {
        if let Some(webhook) = &secrets.webhook {
            // 配置读进来时校验过，解析不了只会是程序写错，退回默认模板
            let template: MessageTemplate = wecom.template.parse().unwrap_or_default();
            notifiers.push(Box::new(WeComNotifier::new(
                webhook,
                wecom.mention_mobiles.clone(),
                template,
            )));
        } else {
            tracing::warn!("企业微信群提醒已开启，但没有可用的机器人地址，已跳过");
            warnings.push(ChannelWarning::WeComWebhookUnreadable);
        }
    }
    let wechat_mp = &config.notify.wechat_mp;
    if wechat_mp.enabled {
        if let Some(secret) = &secrets.wechat_mp_secret {
            if wechat_mp.receiving_open_ids().is_empty() {
                // 发给 0 个人也会被记成「已发」，之后有人打开接收提醒也补不回来：先不当渠道，
                // 有人收了再加上（加上后 enqueue_alertable 会补推列表里的差评）
                tracing::warn!("微信公众号提醒已开启，但没有人打开接收提醒，暂不推送微信");
                warnings.push(ChannelWarning::NoWeChatMpReceivers);
            } else {
                notifiers.push(Box::new(WeChatMpNotifier::new(wechat_mp, secret)));
            }
        } else {
            tracing::warn!("微信公众号提醒已开启，但没有可用的 appsecret，已跳过");
            warnings.push(ChannelWarning::WeChatMpSecretUnreadable);
        }
    }
    Channels {
        dispatcher: Dispatcher::new(notifiers),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::config::{WeChatMpConfig, WeChatMpRecipient};
    use rm_core::notify::{WEBHOOK_PREFIX, WeChatMpSecret, WebhookUrl};

    fn webhook() -> WebhookUrl {
        format!("{WEBHOOK_PREFIX}abcd-1234").parse().unwrap()
    }

    fn no_secrets() -> SavedSecrets {
        SavedSecrets::default()
    }

    fn with_webhook() -> SavedSecrets {
        SavedSecrets {
            webhook: Some(webhook()),
            ..SavedSecrets::default()
        }
    }

    fn with_wechat_mp_secret() -> SavedSecrets {
        let secret: WeChatMpSecret = "0123456789abcdef0123456789abcdef".parse().unwrap();
        SavedSecrets {
            wechat_mp_secret: Some(secret),
            ..SavedSecrets::default()
        }
    }

    fn wechat_mp_on() -> Config {
        let mut config = Config::default();
        config.notify.wechat_mp = WeChatMpConfig {
            enabled: true,
            app_id: "wx0123456789abcdef".into(),
            template_id: "template-0001".into(),
            recipients: vec![WeChatMpRecipient {
                open_id: "o6_bmjrPTlm6_2sgVt7hMZOPfL2M".into(),
                name: String::new(),
                enabled: true,
            }],
        };
        config
    }

    #[test]
    fn toast_follows_config() {
        let mut config = Config::default();
        config.notify.enabled = vec!["toast".into()];
        assert_eq!(
            build_channels(&config, &no_secrets()).dispatcher.ids(),
            ["toast"]
        );
        config.notify.enabled = vec![];
        assert!(
            build_channels(&config, &no_secrets())
                .dispatcher
                .ids()
                .is_empty()
        );
    }

    #[test]
    fn adds_wecom_when_enabled() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        let channels = build_channels(&config, &with_webhook());
        assert_eq!(channels.dispatcher.ids(), ["toast", "wecom"]);
        assert_eq!(channels.warnings, []);
    }

    #[test]
    fn skips_wecom_without_webhook() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(
            build_channels(&config, &no_secrets()).dispatcher.ids(),
            ["toast"]
        );
    }

    #[test]
    fn reports_wecom_without_webhook() {
        let mut config = Config::default();
        config.notify.wecom.enabled = true;
        assert_eq!(
            build_channels(&config, &no_secrets()).warnings,
            [ChannelWarning::WeComWebhookUnreadable],
            "开着却读不到地址要报出来"
        );
        config.notify.wecom.enabled = false;
        assert_eq!(
            build_channels(&config, &no_secrets()).warnings,
            [],
            "没开就不报"
        );
    }

    #[test]
    fn wecom_off_means_no_channel() {
        let config = Config::default();
        assert_eq!(
            build_channels(&config, &with_webhook()).dispatcher.ids(),
            ["toast"]
        );
    }

    #[test]
    fn adds_wechat_mp_when_enabled() {
        let channels = build_channels(&wechat_mp_on(), &with_wechat_mp_secret());
        assert_eq!(channels.dispatcher.ids(), ["toast", "wechat_mp"]);
        assert_eq!(channels.warnings, []);
    }

    #[test]
    fn wechat_mp_off_means_no_channel() {
        let mut config = wechat_mp_on();
        config.notify.wechat_mp.enabled = false;
        assert_eq!(
            build_channels(&config, &with_wechat_mp_secret())
                .dispatcher
                .ids(),
            ["toast"]
        );
    }

    /// 微信开着但一个接收人都没开：不算一个渠道。否则评价会被标成「已发」却谁也没收到，之后再开人也补不回来
    #[test]
    fn wechat_mp_without_receivers_is_not_a_channel() {
        let mut config = wechat_mp_on();
        for recipient in &mut config.notify.wechat_mp.recipients {
            recipient.enabled = false;
        }
        let channels = build_channels(&config, &with_wechat_mp_secret());
        assert_eq!(channels.dispatcher.ids(), ["toast"]);
        assert_eq!(channels.warnings, [ChannelWarning::NoWeChatMpReceivers]);
    }

    #[test]
    fn reports_wechat_mp_without_secret() {
        let channels = build_channels(&wechat_mp_on(), &no_secrets());
        assert_eq!(channels.dispatcher.ids(), ["toast"], "跳过它，别的照常");
        assert_eq!(
            channels.warnings,
            [ChannelWarning::WeChatMpSecretUnreadable]
        );
    }

    #[test]
    fn reports_every_unreadable_channel() {
        let mut config = wechat_mp_on();
        config.notify.wecom.enabled = true;
        assert_eq!(
            build_channels(&config, &no_secrets()).warnings,
            [
                ChannelWarning::WeComWebhookUnreadable,
                ChannelWarning::WeChatMpSecretUnreadable
            ]
        );
    }

    #[test]
    fn wechat_mp_warning_names_appsecret() {
        assert!(
            ChannelWarning::WeChatMpSecretUnreadable
                .message()
                .contains("appsecret")
        );
    }
}
