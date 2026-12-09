//! 密钥保管端口：登录凭据、企业微信机器人地址、微信公众号 appsecret 这类不能明文落盘的东西存在哪、怎么加密，由实现决定。
use super::credentials::Credentials;
use crate::notify::{WeChatMpSecret, WebhookUrl};
use std::error::Error;

/// 密钥存到哪里。实现：[`InMemorySecretStore`](super::InMemorySecretStore)、rm-adapters 的 SQLite 版
/// （Windows 上 DPAPI 加密，安卓上不另外加密）。
pub trait SecretStore: Send {
    /// 没有、空串、解不开（换了 Windows 用户、数据损坏）都是 Ok(None)
    fn load_credentials(&self) -> Result<Option<Credentials>, SecretError>;
    /// 空的凭据 = 清掉
    fn save_credentials(&mut self, credentials: &Credentials) -> Result<(), SecretError>;
    /// 没有、解不开、解出来不是合法地址都是 Ok(None)
    fn load_wecom_webhook(&self) -> Result<Option<WebhookUrl>, SecretError>;
    fn save_wecom_webhook(&mut self, webhook: &WebhookUrl) -> Result<(), SecretError>;
    /// 微信公众号的 appsecret。没有、解不开、解出来格式不对都是 Ok(None)
    fn load_wechat_mp_secret(&self) -> Result<Option<WeChatMpSecret>, SecretError>;
    fn save_wechat_mp_secret(&mut self, secret: &WeChatMpSecret) -> Result<(), SecretError>;
}

/// 密钥保管出错。具体原因（数据库、系统加密接口的报错）在 source 里
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("读写密钥存储失败")]
    Storage {
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    #[error("加密失败")]
    Seal {
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
}
