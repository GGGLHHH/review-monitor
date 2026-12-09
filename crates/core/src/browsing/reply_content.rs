//! 回复评价的内容规则（照网页版的回复框）。
use std::str::FromStr;

/// 网页版回复框的上限
pub const REPLY_MAX_CHARS: usize = 500;

/// 合法的回复内容：去掉了首尾空白，非空，不超过 [`REPLY_MAX_CHARS`] 个字
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyContent(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidReply {
    #[error("回复内容不能为空")]
    Empty,
    #[error("最多 {max} 字，现在 {length} 字", max = REPLY_MAX_CHARS)]
    TooLong { length: usize },
}

impl ReplyContent {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ReplyContent {
    type Err = InvalidReply;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let content = text.trim();
        if content.is_empty() {
            return Err(InvalidReply::Empty);
        }
        let length = content.chars().count();
        if length > REPLY_MAX_CHARS {
            return Err(InvalidReply::TooLong { length });
        }
        Ok(Self(content.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ReplyContent, InvalidReply> {
        text.parse()
    }

    #[test]
    fn reply_content_rules() {
        assert_eq!(parse("  谢谢支持  ").unwrap().as_str(), "谢谢支持");
        assert_eq!(parse(" \n "), Err(InvalidReply::Empty));
        assert!(parse(&"好".repeat(500)).is_ok());
        let too_long = parse(&"好".repeat(501)).unwrap_err();
        assert_eq!(too_long, InvalidReply::TooLong { length: 501 });
        assert!(too_long.to_string().contains("501"));
    }
}
