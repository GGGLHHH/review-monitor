//! 配置：各段的字段、默认值、校验。存在哪、什么格式由 [`ConfigStore`](crate::config_store::ConfigStore) 的实现决定。
use crate::notify::{DEFAULT_TEMPLATE, MessageTemplate};
use crate::reviews::{Platform, Rules};
use std::collections::HashSet;
use std::ops::RangeInclusive;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub poll: PollConfig,
    pub rules: RulesConfig,
    pub notify: NotifyConfig,
}

/// config.toml 的 `[poll]` 段
#[derive(Debug, Clone, PartialEq)]
pub struct PollConfig {
    pub interval_minutes: u32,
    pub jitter_percent: u32,
    pub overlap_minutes: u32,
    pub first_run_lookback_hours: u32,
    pub max_pages: u32,
}

/// config.toml 的 `[rules]` 段
#[derive(Debug, Clone, PartialEq)]
pub struct RulesConfig {
    pub meituan_max_star: f32,
    pub dianping_max_star: f32,
    pub platforms: Vec<Platform>,
    pub only_unreplied: bool,
    pub alert_existing_on_first_run: bool,
}

/// config.toml 的 `[notify]` 段
#[derive(Debug, Clone, PartialEq)]
pub struct NotifyConfig {
    /// 启用的推送渠道 id，例如 ["toast"]。企业微信、微信公众号不写在这里（见 [`WeComConfig::enabled`]、[`WeChatMpConfig::enabled`]）
    pub enabled: Vec<String>,
    pub wecom: WeComConfig,
    pub wechat_mp: WeChatMpConfig,
}

/// config.toml 的 [notify.wecom] 段。机器人地址不在这里（经 SecretStore 加密存）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeComConfig {
    /// 开关只写在这一段、不进 `notify.enabled`：旧版不认识 `wecom` 这个渠道名，会把整份配置判坏，退回旧版时设置就丢了
    pub enabled: bool,
    /// 要 @ 的人的手机号；[`MENTION_ALL`] 表示 @ 所有人
    pub mention_mobiles: Vec<String>,
    /// 消息模板原文，用 [`MessageTemplate`] 解析
    pub template: String,
}

/// config.toml 的 [notify.wechat_mp] 段（微信公众号测试号的模板消息）。appsecret 不在这里（经 SecretStore 加密存）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeChatMpConfig {
    /// 和企业微信一样只写在这一段、不进 `notify.enabled`：旧版不认识这个渠道名，会把整份配置判坏
    pub enabled: bool,
    /// 测试号的 appID：`wx` 开头的 18 位字母数字
    pub app_id: String,
    /// 测试号「模板消息接口」里新建的模板的 ID
    pub template_id: String,
    /// 接收人列表：关注了测试号的人，各自有本机起的名字和「收不收提醒」的开关
    pub recipients: Vec<WeChatMpRecipient>,
}

/// 微信公众号的一个接收人（关注了测试号的微信用户）。名字只存本机：微信的接口不给昵称
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeChatMpRecipient {
    /// 这个人对测试号的 openid
    pub open_id: String,
    /// 本机给他起的名字（如「店长」），方便认人；可以空
    pub name: String,
    /// 收不收提醒。新关注的人默认不收：免得陌生人扫码关注就收到差评
    pub enabled: bool,
}

/// 接收人名字最多几个字（按字符算，去掉首尾空白后）
pub const RECIPIENT_NAME_MAX_CHARS: usize = 20;

/// appID 的长度（含开头的 `wx`）
const APP_ID_CHARS: usize = 18;
/// 模板 ID 的长度上限（微信给的是 43 位）
const TEMPLATE_ID_MAX_CHARS: usize = 64;
/// openid 的长度范围（测试号的是 28 位）
const OPEN_ID_CHARS: RangeInclusive<usize> = 20..=64;

impl WeChatMpConfig {
    /// 填了的值不论开没开都查格式；开着时 appID、模板 ID 必填，至少一个人收提醒（appsecret 不在这里，保存时另查）
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.app_id.is_empty() {
            if self.enabled {
                errors.push("开启微信公众号提醒前，请先填写 appID".into());
            }
        } else if !is_app_id(&self.app_id) {
            errors.push(format!(
                "appID「{}」不对：应为 wx 开头的 18 位字母数字",
                self.app_id
            ));
        }
        // 模板 ID 可以空：发送时从测试号里挑字段对得上的模板
        if !self.template_id.is_empty() && !is_template_id(&self.template_id) {
            errors.push(format!(
                "模板 ID「{}」不对：只能有字母、数字、- 和 _，最多 64 位",
                self.template_id
            ));
        }
        if self.enabled && !self.recipients.iter().any(|recipient| recipient.enabled) {
            errors.push("请至少选一个接收提醒的人".into());
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for recipient in &self.recipients {
            let open_id = recipient.open_id.as_str();
            if !is_open_id(open_id) {
                errors.push(format!(
                    "接收人 openid「{open_id}」不对：应为 20–64 位字母、数字、- 或 _"
                ));
            } else if !seen.insert(open_id) {
                errors.push(format!("接收人 openid「{open_id}」重复了"));
            }
            let name = recipient.name.trim();
            if name.chars().count() > RECIPIENT_NAME_MAX_CHARS {
                errors.push(format!(
                    "接收人名字「{name}」太长：最多 {RECIPIENT_NAME_MAX_CHARS} 个字"
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

impl WeChatMpConfig {
    /// 收提醒的人的 openid，按列表里的先后
    #[must_use]
    pub fn receiving_open_ids(&self) -> Vec<String> {
        self.recipients
            .iter()
            .filter(|recipient| recipient.enabled)
            .map(|recipient| recipient.open_id.clone())
            .collect()
    }
}

fn is_app_id(app_id: &str) -> bool {
    app_id.len() == APP_ID_CHARS
        && app_id.starts_with("wx")
        && app_id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// 字母数字和 `-` `_`
fn is_id_text(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_template_id(template_id: &str) -> bool {
    template_id.len() <= TEMPLATE_ID_MAX_CHARS && is_id_text(template_id)
}

fn is_open_id(open_id: &str) -> bool {
    OPEN_ID_CHARS.contains(&open_id.len()) && is_id_text(open_id)
}

/// `mention_mobiles` 里的这个值表示 @ 所有人
pub const MENTION_ALL: &str = "所有人";

/// [`ConfigStore::load`](crate::config_store::ConfigStore::load) 的结果：用上的配置，以及要给用户看的警告（文件损坏回退了默认值时才有）
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    pub warning: Option<String>,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            interval_minutes: 3,
            jitter_percent: 20,
            overlap_minutes: 120,
            first_run_lookback_hours: 48,
            max_pages: 5,
        }
    }
}
impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
            alert_existing_on_first_run: false,
        }
    }
}
impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: vec!["toast".into()],
            wecom: WeComConfig::default(),
            wechat_mp: WeChatMpConfig::default(),
        }
    }
}
impl Default for WeComConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mention_mobiles: vec![],
            template: DEFAULT_TEMPLATE.to_string(),
        }
    }
}

impl WeComConfig {
    /// 不论开没开都校验：手机号是 11 位数字或「所有人」，模板能用
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors: Vec<String> = self
            .mention_mobiles
            .iter()
            .filter(|mobile| !is_mention_target(mobile))
            .map(|mobile| format!("要 @ 的手机号「{mobile}」不对：应为 11 位数字，或填「所有人」"))
            .collect();
        let template: Result<MessageTemplate, _> = self.template.parse();
        if let Err(e) = template {
            errors.push(e.to_string());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn is_mention_target(mobile: &str) -> bool {
    mobile == MENTION_ALL || (mobile.len() == 11 && mobile.bytes().all(|b| b.is_ascii_digit()))
}

/// `notify.enabled` 里能写的推送渠道 id（企业微信不在这里，见 [`WeComConfig::enabled`]）
pub const KNOWN_NOTIFIERS: &[&str] = &["toast"];

impl Config {
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let poll = &self.poll;
        if !(1..=120).contains(&poll.interval_minutes) {
            errors.push("轮询间隔必须在 1–120 分钟之间".into());
        }
        if poll.jitter_percent > 50 {
            errors.push("随机抖动必须在 0–50% 之间".into());
        }
        if poll.overlap_minutes > 24 * 60 {
            errors.push("重叠回看不能超过 1440 分钟".into());
        }
        if !(1..=24 * 30).contains(&poll.first_run_lookback_hours) {
            errors.push("首次回看必须在 1–720 小时之间".into());
        }
        if !(1..=50).contains(&poll.max_pages) {
            errors.push("最大翻页数必须在 1–50 之间".into());
        }
        let rules = &self.rules;
        let mut check_star = |platform: Platform, max_star: f32| {
            if !(0.5..=5.0).contains(&max_star) {
                errors.push(format!("{}差评阈值必须在 0.5–5 星之间", platform.label()));
            }
        };
        check_star(Platform::Meituan, rules.meituan_max_star);
        check_star(Platform::Dianping, rules.dianping_max_star);
        if rules.platforms.is_empty() {
            errors.push("至少要监控一个平台".into());
        }
        for notifier in &self.notify.enabled {
            if !KNOWN_NOTIFIERS.contains(&notifier.as_str()) {
                errors.push(format!("未知的推送渠道：{notifier}"));
            }
        }
        if let Err(wecom_errors) = self.notify.wecom.validate() {
            errors.extend(wecom_errors);
        }
        if let Err(wechat_mp_errors) = self.notify.wechat_mp.validate() {
            errors.extend(wechat_mp_errors);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    #[must_use]
    pub fn rules(&self) -> Rules {
        Rules {
            meituan_max_star: self.rules.meituan_max_star,
            dianping_max_star: self.rules.dianping_max_star,
            platforms: self.rules.platforms.clone(),
            only_unreplied: self.rules.only_unreplied,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let config = Config::default();
        assert_eq!(
            (
                config.poll.interval_minutes,
                config.poll.jitter_percent,
                config.poll.overlap_minutes
            ),
            (3, 20, 120)
        );
        assert_eq!(
            (config.poll.first_run_lookback_hours, config.poll.max_pages),
            (48, 5)
        );
        assert_eq!(
            (
                config.rules.meituan_max_star,
                config.rules.dianping_max_star
            ),
            (3.5, 3.5)
        );
        assert_eq!(
            config.rules.platforms,
            vec![Platform::Meituan, Platform::Dianping]
        );
        assert!(!config.rules.only_unreplied && !config.rules.alert_existing_on_first_run);
        assert_eq!(config.notify.enabled, vec!["toast".to_string()]);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn wecom_defaults() {
        let wecom = WeComConfig::default();
        assert!(!wecom.enabled);
        assert!(wecom.mention_mobiles.is_empty());
        assert_eq!(wecom.template, DEFAULT_TEMPLATE);
        assert!(wecom.validate().is_ok());
        assert_eq!(Config::default().notify.wecom, wecom);
    }

    #[test]
    fn wecom_validation() {
        let mut wecom = WeComConfig {
            mention_mobiles: vec!["13800000000".into(), MENTION_ALL.into()],
            ..WeComConfig::default()
        };
        assert!(wecom.validate().is_ok());
        for bad in ["1380000000", "1380000000a", "１３８００００００００"] {
            wecom.mention_mobiles = vec![bad.into()];
            let errors = wecom.validate().unwrap_err();
            assert_eq!(errors.len(), 1, "{bad}");
            assert!(errors[0].contains(bad), "{errors:?}");
        }
        wecom.mention_mobiles = vec![];
        wecom.template = String::new();
        assert_eq!(wecom.validate().unwrap_err(), ["消息模板不能为空"]);
        let mut config = Config::default();
        config.notify.wecom = wecom;
        assert!(config.validate().is_err(), "Config 的校验带上企业微信那段");
    }

    const ALICE: &str = "o6_bmjrPTlm6_2sgVt7hMZOPfL2M";
    const BOB: &str = "o6_bmasdasdsad6_2sgVt7hMZOPfL";

    /// 收提醒的接收人
    fn receiving(open_id: &str, name: &str) -> WeChatMpRecipient {
        WeChatMpRecipient {
            open_id: open_id.into(),
            name: name.into(),
            enabled: true,
        }
    }

    /// 不收提醒的接收人
    fn muted(open_id: &str, name: &str) -> WeChatMpRecipient {
        WeChatMpRecipient {
            enabled: false,
            ..receiving(open_id, name)
        }
    }

    fn wechat_mp_on() -> WeChatMpConfig {
        WeChatMpConfig {
            enabled: true,
            app_id: "wx0123456789abcdef".into(),
            template_id: "ngqIpbwh8bUfcSsECmogfXcV14J0tQlEpBO27izEYtY".into(),
            recipients: vec![receiving(ALICE, "店长")],
        }
    }

    #[test]
    fn wechat_mp_defaults() {
        let wechat_mp = WeChatMpConfig::default();
        assert!(!wechat_mp.enabled);
        assert_eq!(wechat_mp.app_id, "");
        assert_eq!(wechat_mp.template_id, "");
        assert!(wechat_mp.recipients.is_empty());
        assert!(wechat_mp.validate().is_ok(), "关着、什么都没填也合法");
        assert_eq!(Config::default().notify.wechat_mp, wechat_mp);
    }

    #[test]
    fn wechat_mp_accepts_filled_values() {
        assert!(wechat_mp_on().validate().is_ok());
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.recipients = vec![
            receiving(&"a".repeat(20), ""),
            muted(&("b-_".repeat(21) + "c"), ""),
        ];
        assert!(wechat_mp.validate().is_ok(), "openid 20–64 位");
    }

    #[test]
    fn wechat_mp_rejects_bad_app_id() {
        for bad in [
            "wx0123456789abcde",
            "wx0123456789abcdef0",
            "xw0123456789abcdef",
            "wx0123456789abcde_",
            "wx０123456789abcde",
        ] {
            let mut wechat_mp = wechat_mp_on();
            wechat_mp.app_id = bad.into();
            let errors = wechat_mp.validate().unwrap_err();
            assert_eq!(errors.len(), 1, "{bad}");
            assert!(errors[0].contains("appID"), "{errors:?}");
        }
    }

    #[test]
    fn wechat_mp_rejects_bad_template_id_and_open_ids() {
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.template_id = "模板 1".into();
        let errors = wechat_mp.validate().unwrap_err();
        assert!(errors[0].contains("模板 ID"), "{errors:?}");
        wechat_mp.template_id = "a".repeat(65);
        assert!(wechat_mp.validate().is_err(), "模板 ID 最多 64 位");
        for bad in [
            "a".repeat(19),
            "a".repeat(65),
            format!("{} ", "a".repeat(20)),
            "o6_bmjrPTlm6_2sgVt7hMZOPfL2Mé".into(),
        ] {
            let mut wechat_mp = wechat_mp_on();
            wechat_mp.recipients = vec![receiving(ALICE, ""), receiving(&bad, "")];
            let errors = wechat_mp.validate().unwrap_err();
            assert_eq!(errors.len(), 1, "{bad}");
            assert!(
                errors[0].contains("openid") && errors[0].contains(&bad),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn wechat_mp_on_needs_every_field() {
        let wechat_mp = WeChatMpConfig {
            enabled: true,
            ..WeChatMpConfig::default()
        };
        let errors = wechat_mp.validate().unwrap_err();
        assert_eq!(errors.len(), 2, "模板 ID 可以空：{errors:?}");
        assert!(errors.iter().any(|e| e.contains("appID")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("接收提醒")), "{errors:?}");
        let off = WeChatMpConfig {
            enabled: false,
            ..wechat_mp
        };
        assert!(off.validate().is_ok(), "关着可以不填");
        let mut config = Config::default();
        config.notify.wechat_mp = WeChatMpConfig {
            enabled: true,
            ..WeChatMpConfig::default()
        };
        assert!(
            config.validate().is_err(),
            "Config 的校验带上微信公众号那段"
        );
    }

    #[test]
    fn wechat_mp_on_needs_someone_receiving() {
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.recipients = vec![muted(ALICE, "店长"), muted(BOB, "")];
        let errors = wechat_mp.validate().unwrap_err();
        assert_eq!(errors, ["请至少选一个接收提醒的人"]);
        wechat_mp.enabled = false;
        assert!(wechat_mp.validate().is_ok(), "关着可以谁都不收");
    }

    #[test]
    fn wechat_mp_rejects_duplicate_open_ids() {
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.recipients = vec![
            receiving(ALICE, "店长"),
            muted(BOB, ""),
            muted(ALICE, "老板"),
        ];
        let errors = wechat_mp.validate().unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("重复") && errors[0].contains(ALICE),
            "{errors:?}"
        );
    }

    #[test]
    fn wechat_mp_limits_name_to_twenty_chars() {
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.recipients = vec![receiving(ALICE, &format!("  {}  ", "店".repeat(20)))];
        assert!(wechat_mp.validate().is_ok(), "20 个汉字正好，首尾空白不算");
        wechat_mp.recipients = vec![receiving(ALICE, &"店".repeat(21))];
        let errors = wechat_mp.validate().unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("名字"), "{errors:?}");
    }

    #[test]
    fn receiving_open_ids_are_enabled_recipients_in_order() {
        let mut wechat_mp = wechat_mp_on();
        wechat_mp.recipients = vec![
            receiving(BOB, ""),
            muted("o6_carol_000000000000000000", ""),
            receiving(ALICE, "店长"),
        ];
        assert_eq!(wechat_mp.receiving_open_ids(), [BOB, ALICE]);
    }

    #[test]
    fn validate_rejects() {
        let mut config = Config::default();
        config.poll.interval_minutes = 0;
        config.poll.jitter_percent = 60;
        config.rules.dianping_max_star = 6.0;
        let errors = config.validate().unwrap_err();
        assert_eq!(errors.len(), 3);
        assert!(errors.iter().any(|m| m.contains("轮询间隔")));
        assert!(errors.iter().any(|m| m.contains("点评差评阈值")));
    }
}
