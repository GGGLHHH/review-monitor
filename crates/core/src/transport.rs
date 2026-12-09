//! 发请求的抽象：Poller 只管拼请求、收结果，怎么发由宿主决定。
use crate::http_request::HttpRequest;

/// 发请求的能力。实现方必须异步：`send` 立刻返回，结果稍后以
/// [`HttpReply`](crate::http_reply::HttpReply) 交回 Poller。
pub trait Transport {
    fn send(&self, request_id: &str, request: HttpRequest);
}
