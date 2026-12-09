//! 解析评价列表接口响应时的错误（轮询的 [`ListPage`](crate::list_page::ListPage) 和评价页的
//! [`FeedbackPage`](crate::feedback_page::FeedbackPage) 共用）。

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ParseError {
    #[error("响应不是合法 JSON")]
    Json,
    #[error("响应结构不符（缺少 {0}），接口可能已变更")]
    Shape(&'static str),
}
