//! 登录状态：Poller 维护，界面、登录 cookie 的交接（app 的 harvest）都看它。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// 刚启动，还没确认
    Unknown,
    In,
    Out,
}
