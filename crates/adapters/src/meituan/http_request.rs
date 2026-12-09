//! 拼好、待发的 HTTP 请求：[`Call::to_http`](super::call::Call::to_http) 生成，[`HttpClient`](super::http_client::HttpClient) 发出。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

impl HttpMethod {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        }
    }
}

/// 一个请求头
#[derive(Debug, Clone, PartialEq)]
pub struct HttpHeader {
    pub name: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<HttpHeader>,
    pub body: Option<String>,
}

#[cfg(test)]
impl HttpRequest {
    /// 某个请求头的值，没有返回 None
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name == name)
            .map(|header| header.value.as_str())
    }
}
