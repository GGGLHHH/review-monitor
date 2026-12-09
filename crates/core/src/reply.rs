//! 回复评价（写操作，公开可见）：请求体和结果判断都照网页版。
use crate::platform::Platform;
use crate::review_key::ReviewKey;
use serde_json::Value;

/// 网页版回复框的上限
pub const REPLY_MAX_CHARS: usize = 500;

/// 网页版「回复」评价的请求体（`followReplyPCNew`）。
/// 网页直接回复评价时调用 `reply(feedback.feedbackId, feedback.replyId, 内容)`，评价对象上没有 replyId，
/// 所以 followId 是 undefined、JSON 里就没有这个字段；platform 是数字（美团 0、点评 1）。
pub fn reply_body(key: ReviewKey, content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("回复内容不能为空".into());
    }
    let length = content.chars().count();
    if length > REPLY_MAX_CHARS {
        return Err(format!("最多 {REPLY_MAX_CHARS} 字，现在 {length} 字"));
    }
    let platform = match key.platform {
        Platform::Meituan => 0,
        Platform::Dianping => 1,
    };
    Ok(serde_json::json!({
        "platform": platform,
        "feedbackId": key.feedback_id,
        "content": content
    })
    .to_string())
}

/// 网页版判断成败的办法：`data.resp.code == 200` 算成功，否则把 `data.resp.msg` 给用户看
pub fn reply_outcome(status: Option<u16>, body: &str) -> Result<(), String> {
    if status != Some(200) {
        return Err(format!("经营宝返回错误（HTTP {}）", status.unwrap_or(0)));
    }
    let value: Value = serde_json::from_str(body)
        .map_err(|_| "经营宝返回的不是 JSON（可能被拦截了）".to_string())?;
    let response = value.get("data").and_then(|data| data.get("resp"));
    let code = response
        .and_then(|response| response.get("code"))
        .and_then(Value::as_i64);
    if code == Some(200) {
        return Ok(());
    }
    let message = response
        .and_then(|response| response.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    Err(if message.is_empty() {
        format!(
            "回复失败（code {}）",
            code.map_or("无".into(), |code| code.to_string())
        )
    } else {
        format!("回复失败：{message}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(platform: Platform, feedback_id: i64) -> ReviewKey {
        ReviewKey {
            platform,
            feedback_id,
        }
    }

    #[test]
    fn reply_body_like_web() {
        let body: Value = serde_json::from_str(
            &reply_body(key(Platform::Dianping, 355), "  谢谢支持  ").unwrap(),
        )
        .unwrap();
        assert_eq!(
            body,
            serde_json::json!({"platform": 1, "feedbackId": 355, "content": "谢谢支持"})
        );
        assert!(body.get("followId").is_none(), "直接回评价不带 followId");
        assert_eq!(
            reply_body(key(Platform::Meituan, 1), " \n ").unwrap_err(),
            "回复内容不能为空"
        );
        assert!(reply_body(key(Platform::Meituan, 1), &"好".repeat(500)).is_ok());
        assert!(
            reply_body(key(Platform::Meituan, 1), &"好".repeat(501))
                .unwrap_err()
                .contains("501")
        );
    }

    #[test]
    fn reply_outcome_like_web() {
        assert!(
            reply_outcome(
                Some(200),
                r#"{"data":{"data":true,"resp":{"code":200,"msg":"成功"}}}"#
            )
            .is_ok()
        );
        assert_eq!(
            reply_outcome(
                Some(200),
                r#"{"data":{"resp":{"code":500,"msg":"含有敏感词"}}}"#
            )
            .unwrap_err(),
            "回复失败：含有敏感词"
        );
        assert!(
            reply_outcome(Some(403), "<html>")
                .unwrap_err()
                .contains("403")
        );
        assert!(reply_outcome(Some(200), "<html>").is_err());
    }
}
