//! 每个请求开一个后台线程发的 [`Transport`]（电脑版、安卓的轮询都用它）。
use crate::client::Client;
use crate::http_reply::HttpReply;
use crate::http_request::HttpRequest;
use crate::transport::Transport;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

/// 每个请求开一个后台线程发；结果攒在通道里，宿主在主循环里 [`drain`](Self::drain) 交给 Poller。
pub struct ThreadTransport {
    client: Client,
    sender: Sender<HttpReply>,
    receiver: Receiver<HttpReply>,
}

impl Default for ThreadTransport {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            client: Client::default(),
            sender,
            receiver,
        }
    }
}

impl ThreadTransport {
    /// 已经回来的结果（不阻塞）
    #[must_use]
    pub fn drain(&self) -> Vec<HttpReply> {
        self.receiver.try_iter().collect()
    }
}

impl Transport for ThreadTransport {
    fn send(&self, request_id: &str, request: HttpRequest) {
        let client = self.client.clone();
        let sender = self.sender.clone();
        let request_id = request_id.to_string();
        thread::spawn(move || {
            let _ = sender.send(client.call(&request_id, &request));
        });
    }
}
