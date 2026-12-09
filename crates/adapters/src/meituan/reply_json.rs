//! 回复接口（`followReplyPCNew`）的结果判断，照网页版。
use rm_core::browsing::ReplyError;
use serde_json::Value;

/// 网页版判断成败的办法：`data.resp.code == 200` 算成功，否则把 `data.resp.msg` 给用户看
pub(crate) fn reply_outcome(status: Option<u16>, body: &str) -> Result<(), ReplyError> {
    let rejected = |message: String| ReplyError::Rejected { message };
    if status != Some(200) {
        return Err(rejected(format!(
            "经营宝返回错误（HTTP {}）",
            status.unwrap_or(0)
        )));
    }
    let value: Value = serde_json::from_str(body)
        .map_err(|_| rejected("经营宝返回的不是 JSON（可能被拦截了）".to_string()))?;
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
    Err(rejected(if message.is_empty() {
        format!(
            "回复失败（code {}）",
            code.map_or("无".into(), |code| code.to_string())
        )
    } else {
        format!("回复失败：{message}")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(message: &str) -> ReplyError {
        ReplyError::Rejected {
            message: message.into(),
        }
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
            rejected("回复失败：含有敏感词")
        );
        assert_eq!(
            reply_outcome(Some(403), "<html>").unwrap_err(),
            rejected("经营宝返回错误（HTTP 403）")
        );
        assert_eq!(
            reply_outcome(Some(200), "<html>").unwrap_err(),
            rejected("经营宝返回的不是 JSON（可能被拦截了）")
        );
        assert_eq!(
            reply_outcome(Some(200), r#"{"data":{"resp":{"code":500}}}"#).unwrap_err(),
            rejected("回复失败（code 500）")
        );
    }
}
