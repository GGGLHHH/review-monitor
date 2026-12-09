//! 评价的去重键：`dp:3550718756` = 平台前缀 + 评价 id。
use crate::platform::Platform;
use std::fmt;
use std::str::FromStr;

/// 一条评价在本程序里的唯一标识。同一个 id 在美团和点评上是两条不同的评价，所以要带上平台。
///
/// 文本形式（`dp:123`）由 [`Display`](fmt::Display) 生成、[`FromStr`] 解析，两边互逆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReviewKey {
    pub platform: Platform,
    pub feedback_id: i64,
}

/// 文本不是 `平台前缀:数字` 的样子（前缀不认识、id 为空、带符号、超出 i64 等）
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("评价编号格式不对（应为 mt:123 或 dp:123）")]
pub struct InvalidReviewKey;

impl FromStr for ReviewKey {
    type Err = InvalidReviewKey;

    /// `dp:3550718756` → (点评, 3550718756)。id 只认纯数字：这个键会出现在外部能触发的链接里
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (prefix, id) = text.split_once(':').ok_or(InvalidReviewKey)?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InvalidReviewKey);
        }
        let platform = Platform::from_prefix(prefix).ok_or(InvalidReviewKey)?;
        let feedback_id: i64 = id.parse().map_err(|_| InvalidReviewKey)?;
        Ok(Self {
            platform,
            feedback_id,
        })
    }
}

impl fmt::Display for ReviewKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.platform.key_prefix(), self.feedback_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ReviewKey, InvalidReviewKey> {
        text.parse()
    }

    #[test]
    fn parse_cases() {
        assert_eq!(
            parse("mt:10578232696"),
            Ok(ReviewKey {
                platform: Platform::Meituan,
                feedback_id: 10578232696
            })
        );
        assert_eq!(parse("dp:-1"), Err(InvalidReviewKey));
        assert_eq!(parse("dp"), Err(InvalidReviewKey));
        assert_eq!(parse("dp:99999999999999999999999"), Err(InvalidReviewKey));
    }

    #[test]
    fn display_matches_stored_key() {
        let key = ReviewKey {
            platform: Platform::Dianping,
            feedback_id: 3550718756,
        };
        assert_eq!(key.to_string(), "dp:3550718756");
        assert_eq!(parse(&key.to_string()), Ok(key));
    }
}
