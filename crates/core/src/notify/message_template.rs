//! 企业微信消息模板：占位符替换，压到企业微信文本消息的字节上限内。
use super::alert::Alert;
use crate::reviews::fmt_star;
use std::str::FromStr;

pub const DEFAULT_TEMPLATE: &str =
    "【新差评】{平台} {星级}★\n门店：{门店}\n时间：{时间}\n内容：{内容}";
pub const PLACEHOLDERS: [&str; 5] = ["{平台}", "{星级}", "{时间}", "{内容}", "{门店}"];
/// 企业微信文本消息 content 的上限（字节，UTF-8）
pub const WECOM_TEXT_MAX_BYTES: usize = 2048;
/// 模板本身的上限：留一半给评价内容
pub const TEMPLATE_MAX_BYTES: usize = 1024;

/// 截断处补的省略号
const ELLIPSIS: &str = "…";
const EMPTY_CONTENT: &str = "（无文字）";
const UNKNOWN_STORE: &str = "未知门店";

/// 新差评发到企业微信群的消息模板。内容原样保存（只用 trim 判空）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageTemplate(String);

/// 模板不能用
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidTemplate {
    #[error("消息模板不能为空")]
    Empty,
    #[error("消息模板太长：最多 1024 字节，现在 {bytes} 字节")]
    TooLong { bytes: usize },
}

impl Default for MessageTemplate {
    fn default() -> Self {
        Self(DEFAULT_TEMPLATE.to_string())
    }
}

impl FromStr for MessageTemplate {
    type Err = InvalidTemplate;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim().is_empty() {
            return Err(InvalidTemplate::Empty);
        }
        if text.len() > TEMPLATE_MAX_BYTES {
            return Err(InvalidTemplate::TooLong { bytes: text.len() });
        }
        Ok(Self(text.to_string()))
    }
}

/// 一条新差评填进模板的各个值（`{内容}` 单独传，截断时要换）
struct Fields {
    platform: &'static str,
    star: String,
    time: String,
    store: String,
}

impl Fields {
    /// 占位符对应的值；不认识的原样留着
    fn value<'a>(&'a self, placeholder: &'a str, content: &'a str) -> &'a str {
        match placeholder {
            "{平台}" => self.platform,
            "{星级}" => &self.star,
            "{时间}" => &self.time,
            "{内容}" => content,
            "{门店}" => &self.store,
            other => other,
        }
    }
}

impl MessageTemplate {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 渲染成企业微信的文本，保证不超过 [`WECOM_TEXT_MAX_BYTES`]。
    ///
    /// 新差评（有平台的提醒）按模板填；系统消息不用模板，是「标题\n正文」。
    /// 超长时先截评价内容（加「…」）；模板本身太长（或 `{内容}` 出现多次）也放不下，就截整段。
    #[must_use]
    pub fn render(&self, alert: &Alert) -> String {
        let Some(platform) = alert.platform else {
            return cut_to_limit(&format!("{}\n{}", alert.title, alert.body));
        };
        let fields = Fields {
            platform: platform.label(),
            star: alert.star.map(fmt_star).unwrap_or_default(),
            time: alert
                .time
                .map(|time| time.format("%m-%d %H:%M").to_string())
                .unwrap_or_default(),
            store: alert
                .store_name
                .clone()
                .unwrap_or_else(|| UNKNOWN_STORE.to_string()),
        };
        let content = alert
            .content
            .as_deref()
            .filter(|content| !content.is_empty())
            .unwrap_or(EMPTY_CONTENT);
        let render_with = |content: &str| fill(&self.0, &fields, content);
        let full = render_with(content);
        if full.len() <= WECOM_TEXT_MAX_BYTES {
            return full;
        }
        // char_ends[n] = 内容前 n 个字符的字节数
        let char_ends: Vec<usize> = content
            .char_indices()
            .map(|(index, _)| index)
            .skip(1)
            .chain([content.len()])
            .collect();
        let shortened = |chars: usize| {
            let end = if chars == 0 { 0 } else { char_ends[chars - 1] };
            render_with(&format!("{}{ELLIPSIS}", &content[..end]))
        };
        let fits = |chars: usize| shortened(chars).len() <= WECOM_TEXT_MAX_BYTES;
        if !fits(0) {
            return cut_to_limit(&shortened(0));
        }
        // 二分找最多能留几个字：fits(low) 一直成立；全文都放不下，所以 high 从字符数开始
        let mut low = 0;
        let mut high = char_ends.len();
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(middle) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        shortened(low)
    }
}

/// 一遍扫过模板替换占位符：填进去的值里就算有 `{门店}` 这样的字也不会再被替换
fn fill(template: &str, fields: &Fields, content: &str) -> String {
    let mut text = String::with_capacity(template.len() + content.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        text.push_str(&rest[..start]);
        let tail = &rest[start..];
        let placeholder = PLACEHOLDERS
            .iter()
            .find(|placeholder| tail.starts_with(**placeholder));
        if let Some(placeholder) = placeholder {
            text.push_str(fields.value(placeholder, content));
            rest = &tail[placeholder.len()..];
        } else {
            text.push('{');
            rest = &tail[1..];
        }
    }
    text.push_str(rest);
    text
}

/// 放不下就在字符边界上截断，末尾补「…」
fn cut_to_limit(text: &str) -> String {
    if text.len() <= WECOM_TEXT_MAX_BYTES {
        return text.to_string();
    }
    let end = text.floor_char_boundary(WECOM_TEXT_MAX_BYTES - ELLIPSIS.len());
    format!("{}{ELLIPSIS}", &text[..end])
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
    fn default_template_renders_review() {
        let alert = Alert::from_review(&review("菜凉了", "江边店"));
        assert_eq!(
            MessageTemplate::default().render(&alert),
            "【新差评】点评 2.5★\n门店：江边店\n时间：11-10 19:49\n内容：菜凉了"
        );
    }

    #[test]
    fn empty_fields_have_fallbacks() {
        let alert = Alert::from_review(&review("", ""));
        let text = MessageTemplate::default().render(&alert);
        assert!(text.contains("内容：（无文字）"), "{text}");
        assert!(text.contains("门店：未知门店"), "{text}");
    }

    #[test]
    fn system_alert_ignores_template() {
        let template: MessageTemplate = "只有{内容}".parse().unwrap();
        let alert = Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。");
        assert_eq!(template.render(&alert), "需要重新登录\n请打开程序登录。");
    }

    #[test]
    fn unknown_placeholder_is_kept() {
        let template: MessageTemplate = "{平台}{未知}{".parse().unwrap();
        let alert = Alert::from_review(&review("x", "店"));
        assert_eq!(template.render(&alert), "点评{未知}{");
    }

    #[test]
    fn content_is_not_expanded_again() {
        let alert = Alert::from_review(&review("{门店}", "江边店"));
        let template: MessageTemplate = "{内容}/{门店}".parse().unwrap();
        assert_eq!(template.render(&alert), "{门店}/江边店");
    }

    #[test]
    fn template_rules() {
        let empty: Result<MessageTemplate, _> = "  ".parse();
        assert_eq!(empty, Err(InvalidTemplate::Empty));
        let too_long: Result<MessageTemplate, _> = "a".repeat(1025).parse();
        assert_eq!(too_long, Err(InvalidTemplate::TooLong { bytes: 1025 }));
        let longest: MessageTemplate = "a".repeat(1024).parse().unwrap();
        assert_eq!(longest.as_str().len(), 1024);
        let kept: MessageTemplate = " 原样 \n".parse().unwrap();
        assert_eq!(kept.as_str(), " 原样 \n", "内容原样保存");
    }

    #[test]
    fn render_truncates_on_char_boundary() {
        for long in ["差".repeat(1000), "😀".repeat(600)] {
            let text = MessageTemplate::default().render(&Alert::from_review(&review(&long, "店")));
            assert!(text.len() <= WECOM_TEXT_MAX_BYTES, "{}", text.len());
            assert!(text.len() > WECOM_TEXT_MAX_BYTES - 8, "{}", text.len());
            assert!(text.ends_with('…'), "{text}");
            assert!(text.contains("门店："), "{text}");
        }
        let filler = "x".repeat(TEMPLATE_MAX_BYTES - 3 * "{内容}".len());
        let template: MessageTemplate =
            format!("{{内容}}{filler}{{内容}}{{内容}}").parse().unwrap();
        assert_eq!(template.as_str().len(), TEMPLATE_MAX_BYTES);
        let text = template.render(&Alert::from_review(&review(&"差".repeat(1000), "店")));
        assert!(text.len() <= WECOM_TEXT_MAX_BYTES, "{}", text.len());
    }

    #[test]
    fn long_system_alert_is_cut() {
        let alert = Alert::system(AlertKind::ApiError, "标题", "错".repeat(1000));
        let text = MessageTemplate::default().render(&alert);
        assert!(text.len() <= WECOM_TEXT_MAX_BYTES, "{}", text.len());
        assert!(text.ends_with('…'), "{text}");
    }
}
