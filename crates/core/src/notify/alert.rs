//! 一条要推送的提醒：新差评，或掉线 / 恢复 / 接口异常这类系统消息。
use crate::reviews::{Platform, Review, fmt_star};
use chrono::{DateTime, Local};
use std::str::FromStr;

/// 正文里评价内容最多显示几个字
const BODY_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    NewBadReview,
    LoginLost,
    LoginRestored,
    ApiError,
}

impl AlertKind {
    /// 存库、传给安卓用的名字
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NewBadReview => "new_bad_review",
            Self::LoginLost => "login_lost",
            Self::LoginRestored => "login_restored",
            Self::ApiError => "api_error",
        }
    }
}

impl AlertKind {
    /// 入队这类系统消息时，同一渠道还没发出的哪类消息就作废了：掉线和已恢复互相顶掉，
    /// 免得网络恢复后群里先收到「已恢复」再收到过时的「需要重新登录」
    #[must_use]
    pub fn supersedes(self) -> Option<AlertKind> {
        match self {
            Self::LoginLost => Some(Self::LoginRestored),
            Self::LoginRestored => Some(Self::LoginLost),
            Self::NewBadReview | Self::ApiError => None,
        }
    }
}

impl FromStr for AlertKind {
    type Err = UnknownAlertKind;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "new_bad_review" => Ok(Self::NewBadReview),
            "login_lost" => Ok(Self::LoginLost),
            "login_restored" => Ok(Self::LoginRestored),
            "api_error" => Ok(Self::ApiError),
            other => Err(UnknownAlertKind {
                text: other.to_string(),
            }),
        }
    }
}

/// 不是 [`AlertKind::as_str`] 给出的名字之一
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("不认识的提醒类型 {text:?}")]
pub struct UnknownAlertKind {
    pub text: String,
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
    /// 评价内容全文（不截断，企业微信模板的 `{内容}` 用）；系统消息没有
    pub content: Option<String>,
    /// 门店名；系统消息、评价里没带门店名时没有
    pub store_name: Option<String>,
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
            content: None,
            store_name: None,
        }
    }

    /// 设置页「发一条测试消息」：按新差评的样子渲染，让人在群里看到模板效果
    #[must_use]
    pub fn test_message(now: DateTime<Local>) -> Alert {
        Self {
            kind: AlertKind::NewBadReview,
            platform: Some(Platform::Meituan),
            star: Some(1.0),
            time: Some(now),
            title: "差评监控：测试消息".into(),
            body: "这是一条测试消息".into(),
            review_key: None,
            content: Some("这是一条测试消息，看到它说明企业微信群提醒已接通。".into()),
            store_name: Some("测试门店".into()),
        }
    }

    /// 设置页给不套企业微信模板的渠道（微信公众号）发的测试消息：只有标题和正文，没有平台、评价 key
    #[must_use]
    pub fn plain_test_message(body: impl Into<String>) -> Alert {
        Self {
            title: "差评监控：测试消息".into(),
            body: body.into(),
            ..Self::system(AlertKind::NewBadReview, "", "")
        }
    }

    /// 认出「同一条提醒」用的标识（发件箱重试时，渠道靠它记住发到一半的进度）：
    /// 差评用评价 key；系统消息、测试消息用 kind + 标题 + 正文
    #[must_use]
    pub fn identity(&self) -> String {
        match &self.review_key {
            Some(key) => format!("review\n{key}"),
            None => format!("{}\n{}\n{}", self.kind.as_str(), self.title, self.body),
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
            content: Some(review.content.clone()),
            store_name: (!review.poi_name.is_empty()).then(|| review.poi_name.clone()),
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
    fn kind_names_roundtrip() {
        for kind in [
            AlertKind::NewBadReview,
            AlertKind::LoginLost,
            AlertKind::LoginRestored,
            AlertKind::ApiError,
        ] {
            let parsed: AlertKind = kind.as_str().parse().unwrap();
            assert_eq!(parsed, kind);
        }
        assert_eq!(AlertKind::NewBadReview.as_str(), "new_bad_review");
        let unknown: Result<AlertKind, _> = "x".parse();
        assert!(unknown.is_err());
    }

    #[test]
    fn from_review_keeps_full_content() {
        let long = "字".repeat(100);
        let mut source = review(&long, 1.0);
        let alert = Alert::from_review(&source);
        assert_eq!(alert.content.as_deref(), Some(long.as_str()));
        assert_eq!(alert.store_name, None, "门店名为空就是没有");
        source.poi_name = "江边店".into();
        assert_eq!(
            Alert::from_review(&source).store_name.as_deref(),
            Some("江边店")
        );
        let system = Alert::system(AlertKind::LoginLost, "t", "b");
        assert_eq!((system.content, system.store_name), (None, None));
    }

    #[test]
    fn login_lost_and_restored_supersede_each_other() {
        assert_eq!(
            AlertKind::LoginRestored.supersedes(),
            Some(AlertKind::LoginLost)
        );
        assert_eq!(
            AlertKind::LoginLost.supersedes(),
            Some(AlertKind::LoginRestored)
        );
        assert_eq!(AlertKind::ApiError.supersedes(), None);
        assert_eq!(AlertKind::NewBadReview.supersedes(), None);
    }

    #[test]
    fn identity_tells_alerts_apart() {
        let bad = Alert::from_review(&review("好难吃", 2.5));
        let mut same_review = Alert::from_review(&review("改过的内容", 1.0));
        assert_eq!(bad.identity(), same_review.identity(), "差评只看评价 key");
        same_review.review_key = Some("dp:2".into());
        assert_ne!(bad.identity(), same_review.identity());
        let lost = Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。");
        assert_eq!(
            lost.identity(),
            Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录。").identity()
        );
        for other in [
            Alert::system(AlertKind::ApiError, "需要重新登录", "请打开程序登录。"),
            Alert::system(AlertKind::LoginLost, "需要重新登录！", "请打开程序登录。"),
            Alert::system(AlertKind::LoginLost, "需要重新登录", "请打开程序登录"),
        ] {
            assert_ne!(lost.identity(), other.identity(), "{other:?}");
        }
    }

    #[test]
    fn plain_test_message_has_no_review_fields() {
        let alert = Alert::plain_test_message("正文");
        assert_eq!(alert.title, "差评监控：测试消息");
        assert_eq!(alert.body, "正文");
        assert_eq!((alert.platform, alert.review_key), (None, None));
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
