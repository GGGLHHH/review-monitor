//! 响应头 Set-Cookie 的解析：和浏览器一样，接口续发的 cookie 要记下来，过期的删掉。
use chrono::DateTime;
use rm_core::monitoring::CookieUpdate;

/// 解析一条 Set-Cookie：过期的（Max-Age≤0 或 Expires 不晚于 now_ms）是删除，其余是设置；
/// 没有 `名字=值` 的返回 None
pub(crate) fn parse_set_cookie(line: &str, now_ms: i64) -> Option<CookieUpdate> {
    let mut parts = line.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() {
        return None;
    }
    let mut expired = false;
    for attribute in parts {
        let (key, value) = attribute.split_once('=').unwrap_or((attribute, ""));
        match key.trim().to_ascii_lowercase().as_str() {
            "max-age" => {
                let max_age: Result<i64, _> = value.trim().parse();
                if max_age.is_ok_and(|seconds| seconds <= 0) {
                    expired = true;
                }
            }
            "expires" => {
                if let Ok(expires) = DateTime::parse_from_rfc2822(value.trim())
                    && expires.timestamp_millis() <= now_ms
                {
                    expired = true;
                }
            }
            _ => {}
        }
    }
    let name = name.to_string();
    Some(if expired {
        CookieUpdate::Remove { name }
    } else {
        CookieUpdate::Set {
            name,
            value: value.to_string(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, value: &str) -> Option<CookieUpdate> {
        Some(CookieUpdate::Set {
            name: name.into(),
            value: value.into(),
        })
    }

    fn remove(name: &str) -> Option<CookieUpdate> {
        Some(CookieUpdate::Remove { name: name.into() })
    }

    #[test]
    fn parse_set_cookie_cases() {
        assert_eq!(
            parse_set_cookie("a=9; Path=/; Domain=.meituan.com; HttpOnly", 0),
            set("a", "9")
        );
        assert_eq!(parse_set_cookie("c=3; Max-Age=3600", 0), set("c", "3"));
        assert_eq!(parse_set_cookie("b=; Max-Age=0", 0), remove("b"));
        assert_eq!(
            parse_set_cookie("c=x; Expires=Thu, 01 Jan 1970 00:00:01 GMT", 5_000),
            remove("c")
        );
        assert_eq!(
            parse_set_cookie("c=x; Expires=Thu, 01 Jan 1970 00:00:01 GMT", 0),
            set("c", "x"),
            "还没到期"
        );
        assert_eq!(parse_set_cookie("garbage", 0), None);
        assert_eq!(parse_set_cookie("=x", 0), None, "没有名字");
    }
}
