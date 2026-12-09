//! 企业微信群机器人地址。地址里的 key 就是发消息的凭据：不进日志、不进配置文件，界面只露末 4 位。
use std::fmt;
use std::str::FromStr;

pub const WEBHOOK_PREFIX: &str = "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=";

/// 界面、日志里露出 key 的末几位
const TAIL_CHARS: usize = 4;

/// 企业微信群机器人地址。Debug 手写，只打 masked()，免得进日志
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookUrl(String);

/// 不是企业微信群机器人的地址
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("机器人地址不对：应为 https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=… 的形式")]
pub struct InvalidWebhookUrl;

impl FromStr for WebhookUrl {
    type Err = InvalidWebhookUrl;

    /// 先去掉首尾空白（粘贴时常带换行）；key 非空、只含 ASCII 字母数字和 `-`
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let key = text.strip_prefix(WEBHOOK_PREFIX).ok_or(InvalidWebhookUrl)?;
        let key_ok = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !key_ok {
            return Err(InvalidWebhookUrl);
        }
        Ok(Self(text.to_string()))
    }
}

impl WebhookUrl {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// key 的末 4 个字符（key 不到 4 个字符就是整个 key）
    #[must_use]
    pub fn key_tail(&self) -> &str {
        let key = self.0.strip_prefix(WEBHOOK_PREFIX).unwrap_or_default();
        // key 只有 ASCII（解析时查过），字节下标就是字符下标
        key.get(key.len().saturating_sub(TAIL_CHARS)..)
            .unwrap_or(key)
    }

    /// 给人看的样子：`…1234`
    #[must_use]
    pub fn masked(&self) -> String {
        format!("…{}", self.key_tail())
    }
}

impl fmt::Debug for WebhookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("WebhookUrl").field(&self.masked()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_trims() {
        let url: WebhookUrl = " https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abcd-1234 \n"
            .parse()
            .unwrap();
        assert_eq!(
            url.as_str(),
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abcd-1234"
        );
        assert_eq!(url.key_tail(), "1234");
        assert_eq!(url.masked(), "…1234");
    }

    #[test]
    fn rejects_other_urls() {
        for text in [
            "http://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abcd",
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=",
            "https://example.com/cgi-bin/webhook/send?key=abcd",
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=ab cd",
        ] {
            let parsed: Result<WebhookUrl, _> = text.parse();
            assert_eq!(parsed, Err(InvalidWebhookUrl), "{text}");
        }
    }

    #[test]
    fn debug_shows_only_key_tail() {
        let url: WebhookUrl = format!("{WEBHOOK_PREFIX}secretkey-0001").parse().unwrap();
        let debug = format!("{url:?}");
        assert!(debug.contains("0001"), "{debug}");
        assert!(!debug.contains("secretkey"), "{debug}");
    }
}
