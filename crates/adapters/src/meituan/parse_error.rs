//! 解析经营宝评价列表响应时的错误（轮询的 [`parse_review_page`](super::list_json::parse_review_page)
//! 和评价页的 [`parse_feedback_page`](super::feedback_json::parse_feedback_page) 共用）。

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ParseError {
    #[error("响应不是合法 JSON")]
    Json,
    #[error("响应结构不符（缺少 {0}），接口可能已变更")]
    Shape(&'static str),
}
