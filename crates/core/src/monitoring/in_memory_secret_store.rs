//! 密钥保管的内存实现。
use super::credentials::Credentials;
use super::secret_store::{SecretError, SecretStore};
use crate::notify::{WeChatMpSecret, WebhookUrl};
use std::sync::{Arc, Mutex, MutexGuard};

/// 内存里的密钥保管：不落盘，测试也用它。
///
/// 克隆出的句柄共享同一份数据（`Arc`），像同一个库文件被再次打开：测试里用它模拟重启。
#[derive(Clone, Default)]
pub struct InMemorySecretStore {
    data: Arc<Mutex<Secrets>>,
}

#[derive(Default)]
struct Secrets {
    /// 不存空的：清掉就是 None
    credentials: Option<Credentials>,
    wecom_webhook: Option<WebhookUrl>,
    wechat_mp_secret: Option<WeChatMpSecret>,
}

impl InMemorySecretStore {
    fn data(&self) -> Result<MutexGuard<'_, Secrets>, SecretError> {
        self.data.lock().map_err(|_| SecretError::Storage {
            source: "内存密钥保管的锁已中毒（之前有人持锁时 panic 过）".into(),
        })
    }
}

impl SecretStore for InMemorySecretStore {
    fn load_credentials(&self) -> Result<Option<Credentials>, SecretError> {
        Ok(self.data()?.credentials.clone())
    }

    fn save_credentials(&mut self, credentials: &Credentials) -> Result<(), SecretError> {
        self.data()?.credentials = (!credentials.is_empty()).then(|| credentials.clone());
        Ok(())
    }

    fn load_wecom_webhook(&self) -> Result<Option<WebhookUrl>, SecretError> {
        Ok(self.data()?.wecom_webhook.clone())
    }

    fn save_wecom_webhook(&mut self, webhook: &WebhookUrl) -> Result<(), SecretError> {
        self.data()?.wecom_webhook = Some(webhook.clone());
        Ok(())
    }

    fn load_wechat_mp_secret(&self) -> Result<Option<WeChatMpSecret>, SecretError> {
        Ok(self.data()?.wechat_mp_secret.clone())
    }

    fn save_wechat_mp_secret(&mut self, secret: &WeChatMpSecret) -> Result<(), SecretError> {
        self.data()?.wechat_mp_secret = Some(secret.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::{WEBHOOK_PREFIX, WeChatMpSecret};

    #[test]
    fn roundtrip_and_clear() {
        let mut secrets = InMemorySecretStore::default();
        assert_eq!(secrets.load_credentials().unwrap(), None, "一开始没有");
        let credentials = Credentials::from_header("bsid=1; a=2", "UA");
        secrets.save_credentials(&credentials).unwrap();
        assert_eq!(
            secrets.load_credentials().unwrap(),
            Some(credentials.clone())
        );
        let reopened = secrets.clone();
        assert_eq!(
            reopened.load_credentials().unwrap(),
            Some(credentials),
            "克隆看得到同一份"
        );
        secrets.save_credentials(&Credentials::default()).unwrap();
        assert_eq!(reopened.load_credentials().unwrap(), None, "存空的 = 清掉");
    }

    #[test]
    fn webhook_roundtrip() {
        let mut secrets = InMemorySecretStore::default();
        assert_eq!(secrets.load_wecom_webhook().unwrap(), None, "一开始没有");
        let webhook: WebhookUrl = format!("{WEBHOOK_PREFIX}abcd-1234").parse().unwrap();
        secrets.save_wecom_webhook(&webhook).unwrap();
        assert_eq!(secrets.clone().load_wecom_webhook().unwrap(), Some(webhook));
    }

    #[test]
    fn wechat_mp_secret_roundtrip() {
        let mut secrets = InMemorySecretStore::default();
        assert_eq!(secrets.load_wechat_mp_secret().unwrap(), None, "一开始没有");
        let secret: WeChatMpSecret = "0123456789abcdef0123456789abcdef".parse().unwrap();
        secrets.save_wechat_mp_secret(&secret).unwrap();
        assert_eq!(
            secrets.clone().load_wechat_mp_secret().unwrap(),
            Some(secret)
        );
    }
}
