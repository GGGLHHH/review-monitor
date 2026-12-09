//! 微信公众号模板消息：把一条提醒拆成用户在测试号页面建的模板里的六个字段（见 [`WECHAT_MP_TEMPLATE`]）。
use super::alert::Alert;
use crate::reviews::fmt_star;

/// 用户在测试号「模板消息接口」里新建模板时照抄的内容；设置页原样显示、可复制
pub const WECHAT_MP_TEMPLATE: &str = "{{title.DATA}}
平台：{{platform.DATA}}
星级：{{star.DATA}}
门店：{{store.DATA}}
时间：{{time.DATA}}
内容：{{content.DATA}}";
/// 内容字段最多几个字（按字符算），超过截断加「…」
pub const WECHAT_MP_CONTENT_MAX_CHARS: usize = 200;

/// 新差评的标题字段
const NEW_BAD_REVIEW_TITLE: &str = "新差评";
/// 系统消息没有的字段填它（微信不让字段留空）
const NO_VALUE: &str = "-";
const EMPTY_CONTENT: &str = "（无文字）";
const UNKNOWN_STORE: &str = "未知门店";
const ELLIPSIS: char = '…';

/// 一条模板消息的各个字段值
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeChatMpMessage {
    pub title: String,
    pub platform: String,
    pub star: String,
    pub store: String,
    pub time: String,
    pub content: String,
}

impl WeChatMpMessage {
    /// 模板里的字段名，按 [`Self::fields`] 的顺序
    pub const FIELD_NAMES: [&'static str; 6] =
        ["title", "platform", "star", "store", "time", "content"];

    /// 新差评（有平台的提醒）按评价填；掉线、恢复、接口连续失败、测试消息只有标题和正文，其余填「-」
    #[must_use]
    pub fn from_alert(alert: &Alert) -> Self {
        let Some(platform) = alert.platform else {
            return Self {
                title: alert.title.clone(),
                platform: NO_VALUE.into(),
                star: NO_VALUE.into(),
                store: NO_VALUE.into(),
                time: NO_VALUE.into(),
                content: cut_content(&alert.body),
            };
        };
        let content = alert
            .content
            .as_deref()
            .filter(|content| !content.is_empty())
            .unwrap_or(EMPTY_CONTENT);
        Self {
            title: NEW_BAD_REVIEW_TITLE.into(),
            platform: platform.label().into(),
            star: alert
                .star
                .map_or_else(|| NO_VALUE.into(), |star| format!("{}★", fmt_star(star))),
            store: alert
                .store_name
                .clone()
                .unwrap_or_else(|| UNKNOWN_STORE.into()),
            time: alert.time.map_or_else(
                || NO_VALUE.into(),
                |time| time.format("%m-%d %H:%M").to_string(),
            ),
            content: cut_content(content),
        }
    }

    /// 字段名和值，按模板里的顺序；字段名就是模板里 `{{名字.DATA}}` 的名字
    #[must_use]
    pub fn fields(&self) -> [(&'static str, &str); 6] {
        [
            ("title", &self.title),
            ("platform", &self.platform),
            ("star", &self.star),
            ("store", &self.store),
            ("time", &self.time),
            ("content", &self.content),
        ]
    }
}

impl From<&Alert> for WeChatMpMessage {
    fn from(alert: &Alert) -> Self {
        Self::from_alert(alert)
    }
}

/// 超过 [`WECHAT_MP_CONTENT_MAX_CHARS`] 个字就截断加「…」（按字符截，不会切坏汉字）
fn cut_content(text: &str) -> String {
    match text.char_indices().nth(WECHAT_MP_CONTENT_MAX_CHARS) {
        Some((end, _)) => format!("{}{ELLIPSIS}", &text[..end]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::AlertKind;
    use crate::reviews::{Platform, Review};
    use chrono::{Local, TimeZone};

    fn review(content: &str, poi_name: &str) -> Review {
        Review {
            key: "dp:1".into(),
            platform: Platform::Dianping,
            feedback_id: 1,
            add_time: Local.with_ymd_and_hms(2026, 11, 10, 19, 49, 0).unwrap(),
            star: 2.5,
            content: content.into(),
            replied: false,
            source: String::new(),
            poi_name: poi_name.into(),
            user_name: String::new(),
        }
    }

    #[test]
    fn review_fills_every_field() {
        let message = WeChatMpMessage::from_alert(&Alert::from_review(&review("菜凉了", "江边店")));
        assert_eq!(
            message.fields(),
            [
                ("title", "新差评"),
                ("platform", "点评"),
                ("star", "2.5★"),
                ("store", "江边店"),
                ("time", "11-10 19:49"),
                ("content", "菜凉了"),
            ]
        );
    }

    #[test]
    fn empty_review_fields_have_fallbacks() {
        let message = WeChatMpMessage::from(&Alert::from_review(&review("", "")));
        assert_eq!(message.store, "未知门店");
        assert_eq!(message.content, "（无文字）");
    }

    #[test]
    fn system_alert_fills_dashes() {
        let alert = Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。");
        let message = WeChatMpMessage::from_alert(&alert);
        assert_eq!(
            message.fields(),
            [
                ("title", "需要重新登录"),
                ("platform", "-"),
                ("star", "-"),
                ("store", "-"),
                ("time", "-"),
                ("content", "请打开程序登录。"),
            ]
        );
    }

    #[test]
    fn test_message_is_plain() {
        let message =
            WeChatMpMessage::from_alert(&Alert::plain_test_message("看到这条说明接通了。"));
        assert_eq!(message.title, "差评监控：测试消息");
        assert_eq!(message.content, "看到这条说明接通了。");
        assert_eq!(message.platform, "-");
    }

    #[test]
    fn long_content_is_cut_on_char_boundary() {
        for unit in ["差", "😀", "a"] {
            let long = unit.repeat(WECHAT_MP_CONTENT_MAX_CHARS + 1);
            let message = WeChatMpMessage::from_alert(&Alert::from_review(&review(&long, "店")));
            assert_eq!(
                message.content,
                format!("{}…", unit.repeat(WECHAT_MP_CONTENT_MAX_CHARS)),
                "{unit}"
            );
        }
        let exact = "差".repeat(WECHAT_MP_CONTENT_MAX_CHARS);
        let message = WeChatMpMessage::from_alert(&Alert::from_review(&review(&exact, "店")));
        assert_eq!(message.content, exact, "正好 200 字不截");
        let system = Alert::system(AlertKind::ApiError, "标题", "错".repeat(300));
        assert_eq!(
            WeChatMpMessage::from_alert(&system).content.chars().count(),
            WECHAT_MP_CONTENT_MAX_CHARS + 1
        );
    }

    #[test]
    fn template_text_names_every_field() {
        let message = WeChatMpMessage::from_alert(&Alert::plain_test_message("x"));
        for (name, _) in message.fields() {
            assert!(
                WECHAT_MP_TEMPLATE.contains(&format!("{{{{{name}.DATA}}}}")),
                "{name}"
            );
        }
        assert_eq!(WECHAT_MP_TEMPLATE.matches(".DATA}}").count(), 6);
    }

    #[test]
    fn field_names_follow_fields() {
        let message = WeChatMpMessage::from_alert(&Alert::from_review(&review("菜凉了", "江边店")));
        let names: Vec<&str> = message.fields().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, WeChatMpMessage::FIELD_NAMES);
    }
}
