//! 微信公众号（测试号）的 appsecret。它和 appID 一起能换到发消息的 access_token，就是凭据：
//! 不进配置文件、日志、报错，界面只露末 4 位。
use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

/// 界面、日志里露出的末几位
const TAIL_CHARS: usize = 4;
/// 测试号给的是 32 位十六进制；放宽到 16–64 位字母数字，免得微信哪天改了长度就填不进
const SECRET_CHARS: RangeInclusive<usize> = 16..=64;

/// 微信公众号的 appsecret。Debug 手写，只打 masked()，免得进日志
#[derive(Clone, PartialEq, Eq)]
pub struct WeChatMpSecret(String);

/// 不像 appsecret
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("appsecret 不对：应为测试号页面上 appsecret 那一串字母数字（通常 32 位）")]
pub struct InvalidWeChatMpSecret;

impl FromStr for WeChatMpSecret {
    type Err = InvalidWeChatMpSecret;

    /// 先去掉首尾空白（粘贴时常带换行）；只含 ASCII 字母数字，16–64 位
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let valid =
            SECRET_CHARS.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric());
        if !valid {
            return Err(InvalidWeChatMpSecret);
        }
        Ok(Self(text.to_string()))
    }
}

impl WeChatMpSecret {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 末 4 个字符
    #[must_use]
    pub fn tail(&self) -> &str {
        // 只有 ASCII（解析时查过），字节下标就是字符下标
        self.0
            .get(self.0.len().saturating_sub(TAIL_CHARS)..)
            .unwrap_or(&self.0)
    }

    /// 给人看的样子：`…1234`
    #[must_use]
    pub fn masked(&self) -> String {
        format!("…{}", self.tail())
    }
}

impl fmt::Debug for WeChatMpSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("WeChatMpSecret")
            .field(&self.masked())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0123456789abcdef0123456789ABCDEF";

    #[test]
    fn parses_valid_and_trims() {
        let secret: WeChatMpSecret = format!(" {SECRET} \n").parse().unwrap();
        assert_eq!(secret.as_str(), SECRET);
        assert_eq!(secret.tail(), "CDEF");
        assert_eq!(secret.masked(), "…CDEF");
    }

    #[test]
    fn rejects_bad_secrets() {
        for text in [
            "",
            "   ",
            "short",
            "0123456789abcdef 0123456789abcdef",
            "0123456789abcdef-0123456789abcdef",
            &"a".repeat(65),
            "０１２３４５６７８９ａｂｃｄｅｆ",
        ] {
            let parsed: Result<WeChatMpSecret, _> = text.parse();
            assert_eq!(parsed, Err(InvalidWeChatMpSecret), "{text}");
        }
    }

    #[test]
    fn debug_shows_only_tail() {
        let secret: WeChatMpSecret = SECRET.parse().unwrap();
        let debug = format!("{secret:?}");
        assert!(debug.contains("CDEF"), "{debug}");
        assert!(!debug.contains("0123456789"), "{debug}");
    }
}
