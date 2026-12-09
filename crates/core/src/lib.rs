//! review-monitor 核心库：与 GUI / WebView 无关的全部业务逻辑。
pub mod activation;
pub mod call;
pub mod client;
pub mod config;
pub mod feedback;
pub mod feedback_page;
pub mod filter_group;
pub mod http_reply;
pub mod http_request;
pub mod list_page;
pub mod monitoring;
pub mod notify;
pub mod parse_error;
pub mod reply;
pub mod reviews;
pub mod site;
pub mod text;
pub mod thread_transport;
pub mod transport;

pub use reviews::{Platform, Review, ReviewKey};
