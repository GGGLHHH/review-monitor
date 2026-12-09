//! 评价页：按网页版的筛选查评价、回复评价。筛选项、星级细筛、回复字数规则是领域知识，在这里；
//! 怎么拼请求、解析响应在适配器里。
mod feedback;
mod feedback_query;
mod filter_group;
mod merchant_console;
mod reply_content;
mod star_band;

pub use feedback::{Feedback, ReplyItem};
pub use feedback_query::FeedbackQuery;
pub use filter_group::{FilterGroup, filter_groups};
pub use merchant_console::{ConsoleReply, FeedbackPage, MerchantConsole, ReplyError};
pub use reply_content::{InvalidReply, REPLY_MAX_CHARS, ReplyContent};
pub use star_band::{star_band_for, stars_in_band};
