//! 密钥保管的 SQLite 实现：登录凭据、企业微信机器人地址、微信公众号 appsecret 存在 data.db 的 state 表里
//! （键 `credentials`、`wecom_webhook`、`wechat_mp_secret`）。
//!
//! 机器人地址、appsecret 的值 = 十六进制小写（封装（UTF-8 文本））。登录凭据的值 = 十六进制小写（封装（JSON））。JSON 的字段和顺序、十六进制、封装方式都和旧版（rm-core 里的
//! `Credentials::seal`）一字不差：升级后不用重新登录，退回旧版也能读新版存的。
#[cfg(windows)]
use crate::dpapi;
use rm_core::monitoring::{Credentials, SecretError, SecretStore};
use rm_core::notify::{WeChatMpSecret, WebhookUrl};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// state 表里存登录凭据的键（旧版就是它）
const CREDENTIALS_KEY: &str = "credentials";
/// state 表里存企业微信机器人地址的键（新版才有，旧版不读它）
const WECOM_WEBHOOK_KEY: &str = "wecom_webhook";
/// state 表里存微信公众号 appsecret 的键
const WECHAT_MP_SECRET_KEY: &str = "wechat_mp_secret";

/// 存库前怎么封装
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretSealing {
    /// DPAPI 加密，只有当前 Windows 用户能解开（Windows 版）
    #[cfg(windows)]
    Dpapi,
    /// 不加密（安卓：数据目录本身是应用私有的）
    Plain,
}

/// 密钥存在 data.db 的 state 表里，和评价存储共用一个库文件（各开各的连接）
pub struct SqliteSecretStore {
    connection: Connection,
    sealing: SecretSealing,
}

/// 存库的 JSON。字段顺序决定旧版能不能读，别动
#[derive(Serialize, Deserialize)]
struct StoredCredentials {
    cookies: BTreeMap<String, String>,
    #[serde(default)]
    user_agent: String,
}

fn storage(error: rusqlite::Error) -> SecretError {
    SecretError::Storage {
        source: Box::new(error),
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

impl SqliteSecretStore {
    /// 打开（没有就新建）库文件，缺 state 表就建上
    ///
    /// # Errors
    ///
    /// 打不开文件、建表失败。
    pub fn open(path: &Path, sealing: SecretSealing) -> Result<Self, SecretError> {
        let connection = Connection::open(path).map_err(storage)?;
        connection
            .execute_batch("CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL);")
            .map_err(storage)?;
        Ok(Self {
            connection,
            sealing,
        })
    }

    fn seal(&self, data: &[u8]) -> Result<Vec<u8>, SecretError> {
        match self.sealing {
            #[cfg(windows)]
            SecretSealing::Dpapi => dpapi::protect(data).map_err(|e| SecretError::Seal {
                source: Box::new(e),
            }),
            SecretSealing::Plain => Ok(data.to_vec()),
        }
    }

    fn unseal(&self, data: &[u8]) -> Option<Vec<u8>> {
        match self.sealing {
            #[cfg(windows)]
            SecretSealing::Dpapi => dpapi::unprotect(data),
            SecretSealing::Plain => Some(data.to_vec()),
        }
    }

    /// state 表里这个键的值；没有、空串都是 None
    fn stored_value(&self, key: &str) -> Result<Option<String>, SecretError> {
        let value: Option<String> = self
            .connection
            .query_row("SELECT v FROM state WHERE k=?1", [key], |row| row.get(0))
            .optional()
            .map_err(storage)?;
        Ok(value.filter(|value| !value.is_empty()))
    }

    /// 十六进制解码再解封；哪一步不成都是 None
    fn unseal_hex(&self, value: &str) -> Option<Vec<u8>> {
        unhex(value).and_then(|sealed| self.unseal(&sealed))
    }

    fn set_value(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.connection
            .execute(
                "INSERT OR REPLACE INTO state(k,v) VALUES(?1,?2)",
                params![key, value],
            )
            .map_err(storage)?;
        Ok(())
    }
}

impl SecretStore for SqliteSecretStore {
    fn load_credentials(&self) -> Result<Option<Credentials>, SecretError> {
        let Some(value) = self.stored_value(CREDENTIALS_KEY)? else {
            return Ok(None);
        };
        let stored: Option<StoredCredentials> = self
            .unseal_hex(&value)
            .and_then(|json| serde_json::from_slice(&json).ok());
        let Some(stored) = stored else {
            tracing::warn!("保存的登录 cookie 解不开（换了 Windows 用户或数据损坏），需要重新登录");
            return Ok(None);
        };
        let credentials = Credentials {
            cookies: stored.cookies,
            user_agent: stored.user_agent,
        };
        Ok((!credentials.is_empty()).then_some(credentials))
    }

    fn save_credentials(&mut self, credentials: &Credentials) -> Result<(), SecretError> {
        if credentials.is_empty() {
            return self.set_value(CREDENTIALS_KEY, "");
        }
        let stored = StoredCredentials {
            cookies: credentials.cookies.clone(),
            user_agent: credentials.user_agent.clone(),
        };
        let json = serde_json::to_vec(&stored).map_err(|e| SecretError::Seal {
            source: Box::new(e),
        })?;
        let sealed = self.seal(&json)?;
        self.set_value(CREDENTIALS_KEY, &hex(&sealed))
    }

    fn load_wecom_webhook(&self) -> Result<Option<WebhookUrl>, SecretError> {
        let Some(value) = self.stored_value(WECOM_WEBHOOK_KEY)? else {
            return Ok(None);
        };
        let webhook: Option<WebhookUrl> = self
            .unseal_hex(&value)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| text.parse().ok());
        if webhook.is_none() {
            tracing::warn!(
                "保存的企业微信机器人地址解不开（换了 Windows 用户或数据损坏），需要重新填写"
            );
        }
        Ok(webhook)
    }

    fn save_wecom_webhook(&mut self, webhook: &WebhookUrl) -> Result<(), SecretError> {
        let sealed = self.seal(webhook.as_str().as_bytes())?;
        self.set_value(WECOM_WEBHOOK_KEY, &hex(&sealed))
    }

    fn load_wechat_mp_secret(&self) -> Result<Option<WeChatMpSecret>, SecretError> {
        let Some(value) = self.stored_value(WECHAT_MP_SECRET_KEY)? else {
            return Ok(None);
        };
        let secret: Option<WeChatMpSecret> = self
            .unseal_hex(&value)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| text.parse().ok());
        if secret.is_none() {
            tracing::warn!(
                "保存的微信公众号 appsecret 解不开（换了 Windows 用户或数据损坏），需要重新填写"
            );
        }
        Ok(secret)
    }

    fn save_wechat_mp_secret(&mut self, secret: &WeChatMpSecret) -> Result<(), SecretError> {
        let sealed = self.seal(secret.as_str().as_bytes())?;
        self.set_value(WECHAT_MP_SECRET_KEY, &hex(&sealed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteReviewStore;
    #[cfg(windows)]
    use crate::dpapi;
    use rm_core::monitoring::{Credentials, ReviewStore, SecretStore};
    use rm_core::notify::{WEBHOOK_PREFIX, WeChatMpSecret, WebhookUrl};
    use rusqlite::Connection;
    use std::path::PathBuf;

    /// 这台机器上能用的封装方式
    fn sealings() -> Vec<SecretSealing> {
        vec![
            #[cfg(windows)]
            SecretSealing::Dpapi,
            SecretSealing::Plain,
        ]
    }

    fn state_value(path: &Path) -> String {
        Connection::open(path)
            .unwrap()
            .query_row("SELECT v FROM state WHERE k='credentials'", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn write_state_value(path: &Path, value: &str) {
        Connection::open(path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO state(k,v) VALUES('credentials',?1)",
                [value],
            )
            .unwrap();
    }

    /// 旧版的封装：Windows 上 DPAPI，安卓上原样
    fn seal_like_old_version(sealing: SecretSealing, data: &[u8]) -> Vec<u8> {
        match sealing {
            #[cfg(windows)]
            SecretSealing::Dpapi => dpapi::protect(data).unwrap(),
            SecretSealing::Plain => data.to_vec(),
        }
    }

    fn unseal(sealing: SecretSealing, data: &[u8]) -> Vec<u8> {
        match sealing {
            #[cfg(windows)]
            SecretSealing::Dpapi => dpapi::unprotect(data).unwrap(),
            SecretSealing::Plain => data.to_vec(),
        }
    }

    fn database(directory: &tempfile::TempDir) -> PathBuf {
        directory.path().join("data.db")
    }

    #[test]
    fn credentials_roundtrip_is_not_plaintext() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let credentials = Credentials::from_header("bsid=秘密; x=1", "Mozilla/5.0");
            SqliteSecretStore::open(&path, sealing)
                .unwrap()
                .save_credentials(&credentials)
                .unwrap();
            let secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            assert_eq!(
                secrets.load_credentials().unwrap(),
                Some(credentials),
                "{sealing:?}"
            );
            assert!(
                !state_value(&path).contains("bsid"),
                "{sealing:?}：存库的是密文/十六进制，不是明文 cookie"
            );
        }
    }

    #[test]
    fn saved_credentials_use_old_json_layout() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            SqliteSecretStore::open(&path, sealing)
                .unwrap()
                .save_credentials(&Credentials::from_header("a=1", "UA"))
                .unwrap();
            let sealed = unhex(&state_value(&path)).unwrap();
            assert_eq!(
                String::from_utf8(unseal(sealing, &sealed)).unwrap(),
                r#"{"cookies":{"a":"1"},"user_agent":"UA"}"#,
                "{sealing:?}：旧版能读的 JSON"
            );
        }
    }

    #[test]
    fn reads_credentials_sealed_by_old_version() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            let old_json = br#"{"cookies":{"com.sankuai.meishi.fe.kdb-bsid":"x"}}"#;
            write_state_value(&path, &hex(&seal_like_old_version(sealing, old_json)));
            let credentials = secrets.load_credentials().unwrap().unwrap();
            assert_eq!(credentials.session(), "x", "{sealing:?}");
            assert_eq!(credentials.user_agent, "", "{sealing:?}：旧版没存 UA");
        }
    }

    #[test]
    fn undecryptable_value_is_none() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            for value in ["zz", "abc", "abcd"] {
                write_state_value(&path, value);
                assert_eq!(
                    secrets.load_credentials().unwrap(),
                    None,
                    "{sealing:?} {value}"
                );
            }
        }
    }

    #[test]
    fn empty_credentials_clear_the_value() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let mut secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            secrets
                .save_credentials(&Credentials::from_header("a=1", "UA"))
                .unwrap();
            secrets.save_credentials(&Credentials::default()).unwrap();
            assert_eq!(state_value(&path), "", "{sealing:?}");
            assert_eq!(secrets.load_credentials().unwrap(), None, "{sealing:?}");
        }
    }

    fn webhook() -> WebhookUrl {
        format!("{WEBHOOK_PREFIX}secretkey-0001").parse().unwrap()
    }

    fn webhook_state_value(path: &Path) -> String {
        Connection::open(path)
            .unwrap()
            .query_row("SELECT v FROM state WHERE k='wecom_webhook'", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn write_webhook_state_value(path: &Path, value: &str) {
        Connection::open(path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO state(k,v) VALUES('wecom_webhook',?1)",
                [value],
            )
            .unwrap();
    }

    #[test]
    fn webhook_roundtrip_is_not_plaintext() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let mut secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            assert_eq!(secrets.load_wecom_webhook().unwrap(), None, "{sealing:?}");
            secrets.save_wecom_webhook(&webhook()).unwrap();
            let reopened = SqliteSecretStore::open(&path, sealing).unwrap();
            assert_eq!(
                reopened.load_wecom_webhook().unwrap(),
                Some(webhook()),
                "{sealing:?}"
            );
            let stored = webhook_state_value(&path);
            assert!(!stored.contains("qyapi"), "{sealing:?}：{stored}");
            assert!(!stored.contains("secretkey"), "{sealing:?}：{stored}");
        }
    }

    #[test]
    fn unreadable_webhook_is_none() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            write_webhook_state_value(&path, "zz");
            assert_eq!(secrets.load_wecom_webhook().unwrap(), None, "{sealing:?}");
            let not_url = hex(&seal_like_old_version(sealing, b"not a url"));
            write_webhook_state_value(&path, &not_url);
            assert_eq!(secrets.load_wecom_webhook().unwrap(), None, "{sealing:?}");
        }
    }

    const WECHAT_MP_SECRET: &str = "0123456789abcdef0123456789abcdef";

    fn wechat_mp_secret() -> WeChatMpSecret {
        WECHAT_MP_SECRET.parse().unwrap()
    }

    fn wechat_mp_state_value(path: &Path) -> String {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT v FROM state WHERE k='wechat_mp_secret'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn write_wechat_mp_state_value(path: &Path, value: &str) {
        Connection::open(path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO state(k,v) VALUES('wechat_mp_secret',?1)",
                [value],
            )
            .unwrap();
    }

    #[test]
    fn wechat_mp_secret_roundtrip_is_not_plaintext() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let mut secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            assert_eq!(
                secrets.load_wechat_mp_secret().unwrap(),
                None,
                "{sealing:?}"
            );
            secrets.save_wechat_mp_secret(&wechat_mp_secret()).unwrap();
            let reopened = SqliteSecretStore::open(&path, sealing).unwrap();
            assert_eq!(
                reopened.load_wechat_mp_secret().unwrap(),
                Some(wechat_mp_secret()),
                "{sealing:?}"
            );
            let stored = wechat_mp_state_value(&path);
            assert!(!stored.contains(WECHAT_MP_SECRET), "{sealing:?}：{stored}");
            assert_eq!(
                reopened.load_wecom_webhook().unwrap(),
                None,
                "{sealing:?}：和机器人地址各存各的"
            );
        }
    }

    #[test]
    fn unreadable_wechat_mp_secret_is_none() {
        for sealing in sealings() {
            let directory = tempfile::tempdir().unwrap();
            let path = database(&directory);
            let secrets = SqliteSecretStore::open(&path, sealing).unwrap();
            write_wechat_mp_state_value(&path, "zz");
            assert_eq!(
                secrets.load_wechat_mp_secret().unwrap(),
                None,
                "{sealing:?}"
            );
            let not_secret = hex(&seal_like_old_version(sealing, b"not a secret!"));
            write_wechat_mp_state_value(&path, &not_secret);
            assert_eq!(
                secrets.load_wechat_mp_secret().unwrap(),
                None,
                "{sealing:?}"
            );
        }
    }

    #[test]
    fn shares_database_with_review_store() {
        let directory = tempfile::tempdir().unwrap();
        let path = database(&directory);
        {
            let mut store = SqliteReviewStore::open(&path).unwrap();
            let mut secrets = SqliteSecretStore::open(&path, SecretSealing::Plain).unwrap();
            store.set_state("initialized", "1").unwrap();
            secrets
                .save_credentials(&Credentials::from_header("a=1", "UA"))
                .unwrap();
        }
        let store = SqliteReviewStore::open(&path).unwrap();
        let secrets = SqliteSecretStore::open(&path, SecretSealing::Plain).unwrap();
        assert_eq!(
            store.get_state("initialized").unwrap().as_deref(),
            Some("1")
        );
        assert_eq!(
            secrets.load_credentials().unwrap(),
            Some(Credentials::from_header("a=1", "UA"))
        );
    }
}
