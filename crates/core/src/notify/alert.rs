//! 一条要推送的提醒：新差评，或掉线 / 恢复 / 接口异常这类系统消息。
use crate::platform::Platform;
use crate::review::Review;
use crate::stars::fmt_star;
use chrono::{DateTime, Local};

/// 正文里评价内容最多显示几个字
const BODY_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    NewBadReview,
    LoginLost,
    LoginRestored,
    ApiError,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub kind: AlertKind,
    pub platform: Option<Platform>,
    pub star: Option<f32>,
    pub time: Option<DateTime<Local>>,
    pub title: String,
    pub body: String,
    pub review_key: Option<String>,
}

impl Alert {
    pub fn system(kind: AlertKind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            kind,
            platform: None,
            star: None,
            time: None,
            title: title.into(),
            body: body.into(),
            review_key: None,
        }
    }

    /// 新差评的提醒：标题带平台和星级，正文是发布时间 + 评价内容（太长截断）
    #[must_use]
    pub fn from_review(review: &Review) -> Self {
        let text: String = review.content.chars().take(BODY_CHARS).collect();
        let text = if text.is_empty() {
            "（无文字）".to_string()
        } else if review.content.chars().count() > BODY_CHARS {
            format!("{text}…")
        } else {
            text
        };
        Self {
            kind: AlertKind::NewBadReview,
            platform: Some(review.platform),
            star: Some(review.star),
            time: Some(review.add_time),
            title: format!(
                "{} {}★ 新差评",
                review.platform.label(),
                fmt_star(review.star)
            ),
            body: format!("{}  {}", review.add_time.format("%m-%d %H:%M"), text),
            review_key: Some(review.key.clone()),
        }
    }
}

impl From<&Review> for Alert {
    fn from(review: &Review) -> Self {
        Self::from_review(review)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn review(content: &str, star: f32) -> Review {
        Review {
            key: "dp:1".into(),
            platform: Platform::Dianping,
            feedback_id: 1,
            add_time: Local.with_ymd_and_hms(2026, 11, 10, 19, 49, 0).unwrap(),
            star,
            content: content.into(),
            replied: false,
            source: String::new(),
            poi_name: String::new(),
            user_name: String::new(),
        }
    }

    #[test]
    fn alert_title_format() {
        let alert = Alert::from_review(&review("好难吃", 2.5));
        assert_eq!(alert.title, "点评 2.5★ 新差评");
        assert_eq!(alert.body, "11-10 19:49  好难吃");
        assert_eq!(
            Alert::from_review(&review("x", 1.0)).title,
            "点评 1★ 新差评"
        );
        let long = "字".repeat(100);
        assert!(Alert::from_review(&review(&long, 1.0)).body.ends_with('…'));
    }

    #[test]
    fn alert_empty_body() {
        assert!(
            Alert::from_review(&review("", 1.0))
                .body
                .ends_with("（无文字）")
        );
    }
}
