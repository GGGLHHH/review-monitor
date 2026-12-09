//! 登录凭证：从登录网页里取出的 cookie（含 httpOnly 的 bsid）和那个网页的 User-Agent。
//!
//! 登录完成后宿主把它交给 Poller，之后所有请求都由程序直接带着它发，网页就可以关掉了。
//! 接口续发的 cookie（[`CookieUpdate`]，由评价来源从 Set-Cookie 解析）会更新它，和浏览器的行为一致，
//! 免得会话因为 cookie 没续上而提前失效。
//! 存在哪、怎么加密由 [`SecretStore`](super::SecretStore) 的实现决定。
use std::collections::BTreeMap;

/// 经营宝的会话凭据（httpOnly），单独带它就能通过鉴权
pub const SESSION_COOKIE: &str = "com.sankuai.meishi.fe.kdb-bsid";

/// 接口续发的一条 cookie（来源从响应的 Set-Cookie 解析出来），[`Credentials::apply`] 按它更新
#[derive(Debug, Clone, PartialEq)]
pub enum CookieUpdate {
    Set {
        name: String,
        value: String,
    },
    /// 已过期（Max-Age≤0 或 Expires 已过），删掉
    Remove {
        name: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Credentials {
    pub cookies: BTreeMap<String, String>,
    pub user_agent: String,
}

impl Credentials {
    /// 浏览器形式的 Cookie 头：`a=1; b=2`
    #[must_use]
    pub fn from_header(header: &str, user_agent: &str) -> Self {
        let cookies: BTreeMap<String, String> = header
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .filter(|(name, _)| !name.is_empty())
            .collect();
        Self {
            cookies,
            user_agent: user_agent.trim().to_string(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    /// 会话凭据的值，没有为空串。它变了就说明重新登录过（可能换了账号）
    pub fn session(&self) -> &str {
        self.cookies.get(SESSION_COOKIE).map_or("", String::as_str)
    }

    #[must_use]
    pub fn header(&self) -> String {
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        pairs.join("; ")
    }

    /// 按来源续发的一条 cookie 更新；返回是否有变化
    pub fn apply(&mut self, update: &CookieUpdate) -> bool {
        match update {
            CookieUpdate::Set { name, value } => {
                self.cookies.insert(name.clone(), value.clone()).as_ref() != Some(value)
            }
            CookieUpdate::Remove { name } => self.cookies.remove(name).is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let credentials = Credentials::from_header(
            " com.sankuai.meishi.fe.kdb-bsid=abc=; _lxsdk=1 ;bad; =x",
            "UA/1",
        );
        assert_eq!(credentials.cookies.len(), 2);
        assert_eq!(
            credentials.cookies["com.sankuai.meishi.fe.kdb-bsid"], "abc=",
            "值里的 = 要保留"
        );
        assert_eq!(
            credentials.header(),
            "_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc="
        );
        assert_eq!(credentials.user_agent, "UA/1");
        assert_eq!(credentials.session(), "abc=");
        assert_eq!(Credentials::from_header("a=1", "").session(), "");
        assert!(Credentials::from_header("", "").is_empty());
    }

    #[test]
    fn apply_cookie_updates() {
        let set = |name: &str, value: &str| CookieUpdate::Set {
            name: name.into(),
            value: value.into(),
        };
        let remove = |name: &str| CookieUpdate::Remove { name: name.into() };
        let mut credentials = Credentials::from_header("a=1; b=2", "");
        assert!(credentials.apply(&set("a", "9")));
        assert!(!credentials.apply(&set("a", "9")), "没变化");
        assert!(credentials.apply(&set("c", "3")));
        assert!(credentials.apply(&remove("b")));
        assert!(credentials.apply(&remove("c")));
        assert_eq!(credentials.header(), "a=9");
        assert!(!credentials.apply(&remove("zzz")));
    }
}
