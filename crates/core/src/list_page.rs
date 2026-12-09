//! 轮询用的评价列表：解析 queryMTFeedbackPCNew / queryDPFeedbackPCNew 的响应。字段说明见 docs/接口调研.md。
use crate::parse_error::ParseError;
use crate::platform::Platform;
use crate::review::Review;
use crate::review_key::ReviewKey;
use crate::text::clean_text;
use chrono::{Local, TimeZone};
use serde_json::Value;

/// 列表接口的一页
#[derive(Debug, Clone, PartialEq)]
pub struct ListPage {
    pub total: u32,
    pub reviews: Vec<Review>,
}

impl ListPage {
    /// 从列表接口的响应正文解析出一页
    pub fn from_json(platform: Platform, body: &str) -> Result<Self, ParseError> {
        let value: Value = serde_json::from_str(body).map_err(|_| ParseError::Json)?;
        let inner = value
            .get("data")
            .and_then(|data| data.get("data"))
            .ok_or(ParseError::Shape("data.data"))?;
        let total = inner.get("total").and_then(Value::as_u64).unwrap_or(0) as u32;
        let list = match inner.get("feedbacks") {
            Some(Value::Array(items)) => items.as_slice(),
            Some(Value::Null) | None if total == 0 => &[][..],
            _ => return Err(ParseError::Shape("data.data.feedbacks")),
        };
        let mut reviews = Vec::with_capacity(list.len());
        for feedback in list {
            reviews.push(review_from_json(platform, feedback)?);
        }
        Ok(Self { total, reviews })
    }
}

fn review_from_json(platform: Platform, feedback: &Value) -> Result<Review, ParseError> {
    let Some(feedback_id) = feedback.get("feedbackId").and_then(Value::as_i64) else {
        return Err(ParseError::Shape("feedbackId"));
    };
    let star = feedback
        .get("accurateScore")
        .and_then(Value::as_f64)
        .or_else(|| feedback.get("score").and_then(Value::as_f64))
        .ok_or(ParseError::Shape("score"))? as f32;
    let add_ms = feedback
        .get("addTime")
        .and_then(Value::as_i64)
        .ok_or(ParseError::Shape("addTime"))?;
    let add_time = Local
        .timestamp_millis_opt(add_ms)
        .single()
        .ok_or(ParseError::Shape("addTime"))?;
    let non_empty = |key: &str| {
        feedback
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    };
    let replied = feedback
        .get("replyCount")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        > 0
        || non_empty("merchantReplyList")
        || non_empty("replyList");
    let text = |key: &str| {
        feedback
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let key = ReviewKey {
        platform,
        feedback_id,
    };
    Ok(Review {
        key: key.to_string(),
        platform,
        feedback_id,
        add_time,
        star,
        content: clean_text(&text("content")),
        replied,
        source: text("sourceDesc"),
        poi_name: text("poiName"),
        user_name: text("userName"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MT: &str = include_str!("../tests/fixtures/mt_list.json");
    const DP: &str = include_str!("../tests/fixtures/dp_list.json");

    #[test]
    fn parse_mt_fixture() {
        let page = ListPage::from_json(Platform::Meituan, MT).unwrap();
        assert_eq!(page.total, 7);
        let first = &page.reviews[0];
        assert_eq!(first.key, "mt:10566010284");
        assert_eq!(first.star, 1.0);
        assert!(!first.replied);
        assert_eq!(first.content, "");
        assert_eq!(page.reviews[1].star, 0.5, "优先 accurateScore");
        assert!(page.reviews[2].replied, "merchantReplyList 非空算已回复");
    }

    #[test]
    fn parse_dp_fixture() {
        let page = ListPage::from_json(Platform::Dianping, DP).unwrap();
        assert_eq!(page.total, 24);
        let first = &page.reviews[0];
        assert_eq!(first.key, "dp:3550718756");
        assert_eq!(first.star, 2.5);
        assert!(!first.content.contains("<img"));
        assert_eq!(first.content, "感觉真的好难吃啊 贵就贵在风景好");
        assert_eq!(page.reviews[1].star, 4.0, "无 accurateScore 时回退 score");
        assert!(page.reviews[1].replied);
    }

    #[test]
    fn parse_rejects_non_json_and_bad_shape() {
        assert_eq!(
            ListPage::from_json(Platform::Meituan, "<html>").unwrap_err(),
            ParseError::Json
        );
        assert_eq!(
            ListPage::from_json(Platform::Meituan, r#"{"code":401}"#).unwrap_err(),
            ParseError::Shape("data.data")
        );
    }

    #[test]
    fn parse_empty_list() {
        let page = ListPage::from_json(
            Platform::Dianping,
            r#"{"data":{"data":{"total":0,"feedbacks":null}}}"#,
        )
        .unwrap();
        assert_eq!(page.total, 0);
        assert!(page.reviews.is_empty());
    }
}
