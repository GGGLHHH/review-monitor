//! 账号相关接口的响应：「我是谁」（getUserInfo）和门店列表（getCityPoiListSimple）。
use rm_core::monitoring::StoreId;
use serde_json::Value;

/// getUserInfo 的正文是否表示已登录。实测已登录时返回
/// `{"user":{"id":100000001,"login":"demo_sub",...}}`；兼容 `data` 包一层的格式。
/// 登录失效时接口会跳转到登录页（拿到的是 HTML）或返回错误码，都判为没登录。
/// HTTP 状态码、网络错误由调用方先判。
pub(crate) fn is_logged_in(body: &str) -> bool {
    let Ok(value): Result<Value, _> = serde_json::from_str(body) else {
        return false;
    };
    let code_bad = ["code", "status"].iter().any(|key| {
        value
            .get(*key)
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0 && code != 200)
    });
    let user = value
        .get("user")
        .or_else(|| value.get("data").and_then(|data| data.get("user")))
        .or_else(|| value.get("data"));
    let has_user = user.is_some_and(|user| {
        user.is_object()
            && ["login", "id", "userId", "accountName"]
                .iter()
                .any(|key| user.get(*key).is_some_and(|field| !field.is_null()))
    });
    !code_bad && has_user
}

/// 从 getCityPoiListSimple 响应里递归收集门店 ID（poiId / poiIdStr），去重、保持出现顺序
pub(crate) fn parse_store_ids(body: &str) -> Vec<StoreId> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, field) in map {
                    if key == "poiId" || key == "poiIdStr" {
                        let id = match field {
                            Value::Number(number) => number.to_string(),
                            Value::String(text) => text.clone(),
                            _ => String::new(),
                        };
                        if !id.is_empty() && id != "0" && !out.contains(&id) {
                            out.push(id);
                        }
                    } else {
                        walk(field, out);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, out);
                }
            }
            _ => {}
        }
    }
    let mut ids = Vec::new();
    if let Ok(value) = serde_json::from_str(body) {
        walk(&value, &mut ids);
    }
    ids.into_iter().map(StoreId::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 实测的 getUserInfo 已登录响应
    const WHO: &str = r#"{"user":{"id":100000001,"login":"demo_sub","bizacctid":100000001,"aclUserID":null,"userId":100000001}}"#;
    const POIS: &str =
        r#"{"data":{"data":[{"cityName":"武汉","poiList":[{"poiId":10000001,"poiName":"店"}]}]}}"#;
    /// 登录失效时 whoami 被跳到登录页
    const LOGIN_HTML: &str = "<!doctype html><title>登录</title>";

    fn ids(texts: &[&str]) -> Vec<StoreId> {
        texts
            .iter()
            .map(|text| StoreId::from(text.to_string()))
            .collect()
    }

    #[test]
    fn whoami_and_pois_parsing() {
        assert!(is_logged_in(WHO));
        assert!(is_logged_in(r#"{"data":{"accountName":"a"},"code":0}"#));
        assert!(!is_logged_in(r#"{"code":401,"data":null}"#));
        assert!(!is_logged_in(r#"{"user":null}"#));
        assert!(!is_logged_in(r#"{"user":{}}"#));
        assert!(!is_logged_in(LOGIN_HTML));
        assert_eq!(parse_store_ids(POIS), ids(&["10000001"]));
        assert_eq!(
            parse_store_ids(r#"{"a":[{"poiIdStr":"1"},{"poiId":1},{"poiId":2}]}"#),
            ids(&["1", "2"])
        );
        assert!(parse_store_ids(LOGIN_HTML).is_empty());
    }
}
