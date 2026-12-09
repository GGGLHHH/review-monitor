//! 经营宝（美团商家后台）接口的适配器：直连 HTTP（ureq）、拼请求、解析 JSON、判断掉线。
//! 同一个 [`MeituanClient`] 既是轮询用的评价来源，也是评价页端口。
mod account_json;
mod call;
mod feedback_json;
mod http_client;
mod http_reply;
mod http_request;
mod list_json;
mod meituan_client;
mod parse_error;
mod reply_json;
mod request_body;
mod set_cookie;
mod site;
mod text;

pub use meituan_client::MeituanClient;
pub use site::{BASE, REVIEWS_PAGE, START_URL};
