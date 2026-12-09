//! 关注了微信公众号（测试号）的人。
use chrono::{DateTime, Local};

/// 关注了测试号的一个微信用户（从微信拉的关注者列表里来）。微信接口不给昵称，所以只有 openid 和关注时间
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeChatMpFollower {
    pub open_id: String,
    /// 关注的时间；微信没给、没查到就是 None
    pub subscribed_at: Option<DateTime<Local>>,
}
