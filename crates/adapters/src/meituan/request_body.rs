//! 发给经营宝的 JSON 请求体：轮询的评价列表、评价页的评价列表、回复评价。
use rm_core::browsing::{FeedbackQuery, ReplyContent};
use rm_core::monitoring::{PAGE_SIZE, StoreId};
use rm_core::reviews::{Platform, ReviewKey, TimeRange};
use serde_json::{Map, Value};

/// 轮询的评价列表请求体：一家门店、一个时间窗、第 page 页，其余筛选全发「全部」
pub(crate) fn poll_list_body(store: &StoreId, window: TimeRange, page: u32) -> String {
    serde_json::json!({
        "pageNo": page, "pageSize": PAGE_SIZE, "poiId": store.as_str(),
        "startTime": window.start_ms, "endTime": window.end_ms,
        "replyType": "全部", "starType": "全部", "sourceType": "全部", "userType": "全部",
        "timeType": "全部",
    })
    .to_string()
}

/// 评价页的列表请求体：网页把每组筛选的 `filterKey = 选中的值` 原样放进去，时间范围另算成 `startTime / endTime`
pub(crate) fn browse_list_body(query: &FeedbackQuery, store: &StoreId) -> String {
    let mut body = Map::new();
    for (key, value) in &query.filters {
        body.insert((*key).into(), value.as_str().into());
    }
    body.insert("pageNo".into(), query.page.into());
    body.insert("pageSize".into(), query.page_size.into());
    body.insert("poiId".into(), store.as_str().into());
    body.insert("startTime".into(), query.time_range.start_ms.into());
    body.insert("endTime".into(), query.time_range.end_ms.into());
    Value::Object(body).to_string()
}

/// 网页版「回复」评价的请求体（`followReplyPCNew`）。
/// 网页直接回复评价时调用 `reply(feedback.feedbackId, feedback.replyId, 内容)`，评价对象上没有 replyId，
/// 所以 followId 是 undefined、JSON 里就没有这个字段；platform 是数字（美团 0、点评 1）。
pub(crate) fn reply_body(key: ReviewKey, content: &ReplyContent) -> String {
    let platform = match key.platform {
        Platform::Meituan => 0,
        Platform::Dianping => 1,
    };
    serde_json::json!({
        "platform": platform,
        "feedbackId": key.feedback_id,
        "content": content.as_str()
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Local, NaiveDate, TimeZone};
    use std::collections::BTreeMap;

    fn at(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Local> {
        Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(year, month, day)
                    .unwrap()
                    .and_hms_opt(hour, 0, 0)
                    .unwrap(),
            )
            .unwrap()
    }

    fn store(id: &str) -> StoreId {
        StoreId::from(id.to_string())
    }

    #[test]
    fn poll_list_body_uses_window_and_store() {
        let window = TimeRange {
            start_ms: 1_000,
            end_ms: 2_000,
        };
        let body: Value =
            serde_json::from_str(&poll_list_body(&store("10000001"), window, 3)).unwrap();
        assert_eq!(body["poiId"], "10000001");
        assert_eq!(body["starType"], "全部");
        assert_eq!(body["pageSize"], 20);
        assert_eq!(body["pageNo"], 3);
        assert_eq!(
            (body["startTime"].as_i64(), body["endTime"].as_i64()),
            (Some(1_000), Some(2_000))
        );
        for key in ["replyType", "sourceType", "userType", "timeType"] {
            assert_eq!(body[key], "全部", "{key}");
        }
    }

    #[test]
    fn browse_list_body_carries_query() {
        let now = at(2026, 11, 13, 15);
        let mut picked = BTreeMap::new();
        picked.insert("starType".to_string(), "差评".to_string());
        picked.insert("userType".to_string(), "回头客".to_string());
        picked.insert("timeType".to_string(), "全部".to_string());
        let query = FeedbackQuery::from_selection(Platform::Dianping, 2, 20, &picked, &[], now);
        let dp: Value = serde_json::from_str(&browse_list_body(&query, &store("72"))).unwrap();
        assert_eq!(
            (
                dp["starType"].as_str(),
                dp["userType"].as_str(),
                dp["replyType"].as_str()
            ),
            (Some("差评"), Some("回头客"), Some("未回复"))
        );
        assert_eq!(
            (
                dp["pageNo"].as_u64(),
                dp["poiId"].as_str(),
                dp["startTime"].as_i64()
            ),
            (Some(2), Some("72"), Some(-1))
        );
        assert_eq!(
            (dp["pageSize"].as_u64(), dp["endTime"].as_i64()),
            (Some(20), Some(-1))
        );
        let query = FeedbackQuery::from_selection(Platform::Meituan, 0, 20, &picked, &[], now);
        let mt: Value = serde_json::from_str(&browse_list_body(&query, &store("72"))).unwrap();
        assert_eq!(
            (
                mt["starType"].as_str(),
                mt["userType"].as_str(),
                mt["pageNo"].as_u64()
            ),
            (Some("全部"), Some("全部"), Some(1))
        );
    }

    #[test]
    fn reply_body_like_web() {
        let key = |platform, feedback_id| ReviewKey {
            platform,
            feedback_id,
        };
        let content: ReplyContent = "  谢谢支持  ".parse().unwrap();
        let body: Value =
            serde_json::from_str(&reply_body(key(Platform::Dianping, 355), &content)).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"platform": 1, "feedbackId": 355, "content": "谢谢支持"})
        );
        assert!(body.get("followId").is_none(), "直接回评价不带 followId");
        let body: Value =
            serde_json::from_str(&reply_body(key(Platform::Meituan, 1), &content)).unwrap();
        assert_eq!(body["platform"], 0);
    }
}
