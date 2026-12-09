//! 点通知后的跳转：通知里带一个 `review-monitor://` 链接，系统拉起程序时把它当参数传进来。
//!
//! 这个协议任何网页都能触发，所以解析要严格：只认三种动作，评价 id 必须是数字。
use crate::notify::{Alert, AlertKind};
use crate::review_key::ReviewKey;
use std::str::FromStr;

pub const SCHEME: &str = "review-monitor";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activation {
    /// 只打开主窗口
    Open,
    /// 打开「后台页面」（比如去重新登录）
    Backend,
    /// 打开后台评价页并定位到这条评价
    Review(ReviewKey),
}

/// 不是本程序的链接（命令行里的其他参数、别的协议）
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("不是 review-monitor:// 链接")]
pub struct ForeignLink;

impl Activation {
    #[must_use]
    pub fn uri(&self) -> String {
        match self {
            Activation::Open => format!("{SCHEME}://open"),
            Activation::Backend => format!("{SCHEME}://open?page=backend"),
            Activation::Review(key) => format!("{SCHEME}://open?review={key}"),
        }
    }

    /// 对应的评价，只有 Review 有
    #[must_use]
    pub fn review_key(&self) -> Option<ReviewKey> {
        match self {
            Activation::Review(key) => Some(*key),
            Activation::Open | Activation::Backend => None,
        }
    }
}

/// 解析命令行里的链接。不是本程序的链接返回 [`ForeignLink`]；是本程序的但看不懂，按 Open 处理。
impl FromStr for Activation {
    type Err = ForeignLink;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim().trim_matches('"');
        let (scheme, rest) = text.split_once(':').ok_or(ForeignLink)?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return Err(ForeignLink);
        }
        let query = rest.split_once('?').map_or("", |(_, query)| query);
        for pair in query.split('&') {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = value.trim_end_matches('/');
            match name {
                "review" => {
                    let key: Result<ReviewKey, _> =
                        value.replace("%3A", ":").replace("%3a", ":").parse();
                    if let Ok(key) = key {
                        return Ok(Activation::Review(key));
                    }
                }
                "page" if value == "backend" => return Ok(Activation::Backend),
                _ => {}
            }
        }
        Ok(Activation::Open)
    }
}

/// 一条通知点开后应该去哪
impl From<&Alert> for Activation {
    fn from(alert: &Alert) -> Self {
        let key: Option<ReviewKey> = alert
            .review_key
            .as_deref()
            .and_then(|text| text.parse().ok());
        if let Some(key) = key {
            return Activation::Review(key);
        }
        match alert.kind {
            AlertKind::LoginLost => Activation::Backend,
            AlertKind::NewBadReview | AlertKind::LoginRestored | AlertKind::ApiError => {
                Activation::Open
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Platform;

    fn parse(text: &str) -> Result<Activation, ForeignLink> {
        text.parse()
    }

    fn review(platform: Platform, feedback_id: i64) -> Activation {
        Activation::Review(ReviewKey {
            platform,
            feedback_id,
        })
    }

    #[test]
    fn roundtrip_all_kinds() {
        let all_kinds = [
            Activation::Open,
            Activation::Backend,
            review(Platform::Dianping, 3550718756),
            review(Platform::Meituan, 10580084627),
        ];
        for activation in all_kinds {
            assert_eq!(
                parse(&activation.uri()),
                Ok(activation.clone()),
                "{}",
                activation.uri()
            );
        }
    }

    #[test]
    fn review_uri_format() {
        let activation = review(Platform::Dianping, 3550718756);
        assert_eq!(
            activation.uri(),
            "review-monitor://open?review=dp:3550718756"
        );
        assert_eq!(
            activation
                .review_key()
                .map(|key| key.to_string())
                .as_deref(),
            Some("dp:3550718756")
        );
    }

    #[test]
    fn tolerates_shell_variants() {
        // 系统可能补斜杠、加引号、把冒号转义、改大小写
        let want = Ok(review(Platform::Dianping, 42));
        assert_eq!(parse("\"review-monitor://open/?review=dp:42\""), want);
        assert_eq!(parse("review-monitor://open?review=dp%3A42/"), want);
        assert_eq!(parse("REVIEW-MONITOR://open?review=dp:42"), want);
    }

    #[test]
    fn rejects_foreign_and_bad_input() {
        assert_eq!(parse("--flag"), Err(ForeignLink));
        assert_eq!(parse("https://example.com/?review=dp:1"), Err(ForeignLink));
        assert_eq!(parse("C:\\path\\file.txt"), Err(ForeignLink));
        // 本程序的链接但参数不合法：只打开主窗口
        assert_eq!(
            parse("review-monitor://open?review=dp:12;rm"),
            Ok(Activation::Open)
        );
        assert_eq!(
            parse("review-monitor://open?review=xx:12"),
            Ok(Activation::Open)
        );
        assert_eq!(
            parse("review-monitor://open?review=dp:"),
            Ok(Activation::Open)
        );
        assert_eq!(parse("review-monitor://whatever"), Ok(Activation::Open));
    }

    #[test]
    fn alert_targets() {
        let mut alert = Alert::system(AlertKind::NewBadReview, "t", "b");
        alert.review_key = Some("dp:7".into());
        assert_eq!(Activation::from(&alert), review(Platform::Dianping, 7));
        assert_eq!(
            Activation::from(&Alert::system(AlertKind::LoginLost, "t", "b")),
            Activation::Backend
        );
        assert_eq!(
            Activation::from(&Alert::system(AlertKind::ApiError, "t", "b")),
            Activation::Open
        );
        assert_eq!(
            Activation::from(&Alert::system(AlertKind::LoginRestored, "t", "b")),
            Activation::Open
        );
    }
}
