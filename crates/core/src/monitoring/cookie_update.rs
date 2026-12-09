//! 接口续发的一条 cookie：评价来源、评价页从响应的 Set-Cookie 解析出来，Poller 按它更新保存的凭据。

/// 接口续发的一条 cookie，[`Credentials::apply`](super::Credentials::apply) 按它更新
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
