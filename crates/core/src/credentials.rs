//! 登录凭证：从登录网页里取出的 cookie（含 httpOnly 的 bsid）和那个网页的 User-Agent。
//!
//! 登录完成后宿主把它交给 Poller，之后所有请求都由程序直接带着它发，网页就可以关掉了。
//! 接口响应里的 Set-Cookie 会更新它，和浏览器的行为一致，免得会话因为 cookie 没续上而提前失效。
//! 存在 data.db 的 state 表里；Windows 上先用 DPAPI 加密（只有当前 Windows 用户能解开），
//! 安卓的数据目录本身是应用私有的，不另外加密。
use chrono::DateTime;
use std::collections::BTreeMap;

/// 经营宝的会话凭据（httpOnly），单独带它就能通过鉴权
pub const SESSION_COOKIE: &str = "com.sankuai.meishi.fe.kdb-bsid";

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Credentials {
    pub cookies: BTreeMap<String, String>,
    #[serde(default)]
    pub user_agent: String,
}

impl Credentials {
    /// 浏览器形式的 Cookie 头：`a=1; b=2`
    #[must_use]
    pub fn from_header(header: &str, user_agent: &str) -> Self {
        let cookies: BTreeMap<String, String> = header
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .filter(|(name, _)| !name.is_empty())
            .collect();
        Self {
            cookies,
            user_agent: user_agent.trim().to_string(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    /// 会话凭据的值，没有为空串。它变了就说明重新登录过（可能换了账号）
    pub fn session(&self) -> &str {
        self.cookies.get(SESSION_COOKIE).map_or("", String::as_str)
    }

    #[must_use]
    pub fn header(&self) -> String {
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        pairs.join("; ")
    }

    /// 按一条 Set-Cookie 更新；返回是否有变化。过期（Max-Age≤0 或 Expires 已过）的删掉。
    pub fn apply_set_cookie(&mut self, line: &str, now_ms: i64) -> bool {
        let mut parts = line.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else {
            return false;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() {
            return false;
        }
        let mut expired = false;
        for attribute in parts {
            let (key, value) = attribute.split_once('=').unwrap_or((attribute, ""));
            match key.trim().to_ascii_lowercase().as_str() {
                "max-age" => {
                    let max_age: Result<i64, _> = value.trim().parse();
                    if max_age.is_ok_and(|seconds| seconds <= 0) {
                        expired = true;
                    }
                }
                "expires" => {
                    if let Ok(expires) = DateTime::parse_from_rfc2822(value.trim())
                        && expires.timestamp_millis() <= now_ms
                    {
                        expired = true;
                    }
                }
                _ => {}
            }
        }
        if expired {
            return self.cookies.remove(name).is_some();
        }
        self.cookies
            .insert(name.to_string(), value.to_string())
            .as_deref()
            != Some(value)
    }

    #[must_use]
    pub fn seal(&self) -> String {
        hex(&sys::protect(
            serde_json::to_string(self).unwrap_or_default().as_bytes(),
        ))
    }

    /// 解不开（换了 Windows 用户、数据损坏）就当没有凭证，重新登录即可
    #[must_use]
    pub fn unseal(sealed: &str) -> Option<Self> {
        let raw = unhex(sealed)?;
        serde_json::from_slice(&sys::unprotect(&raw)?).ok()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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

#[cfg(windows)]
mod sys {
    #![expect(unsafe_code, reason = "Windows 的 DPAPI 只能经 FFI 调")]
    use std::slice;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: 只在 CryptProtectData / CryptUnprotectData 成功后调用：out 指向系统分配的 cbData 字节（DPAPI 的输出带头部，不会是空的），
        // 释放之前一直有效；这里先复制出来
        let bytes = unsafe { slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: pbData 是系统用 LocalAlloc 分配的，只在这里释放一次，之后不再用
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        }
        bytes
    }

    pub fn protect(data: &[u8]) -> Vec<u8> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: input 借用 data，调用期间 data 一直活着且系统只读它；out 是本地变量，由系统写入
        match unsafe {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } {
            Ok(()) => take(out),
            Err(e) => {
                tracing::error!("DPAPI 加密失败: {e}");
                Vec::new()
            }
        }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: 同 protect：input 借用 data、系统只读；out 是本地变量
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .ok()?;
        Some(take(out))
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn protect(data: &[u8]) -> Vec<u8> {
        data.to_vec()
    }
    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let credentials = Credentials::from_header(
            " com.sankuai.meishi.fe.kdb-bsid=abc=; _lxsdk=1 ;bad; =x",
            "UA/1",
        );
        assert_eq!(credentials.cookies.len(), 2);
        assert_eq!(
            credentials.cookies["com.sankuai.meishi.fe.kdb-bsid"], "abc=",
            "值里的 = 要保留"
        );
        assert_eq!(
            credentials.header(),
            "_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc="
        );
        assert_eq!(credentials.user_agent, "UA/1");
        assert_eq!(credentials.session(), "abc=");
        assert_eq!(Credentials::from_header("a=1", "").session(), "");
        assert!(Credentials::from_header("", "").is_empty());
    }

    #[test]
    fn set_cookie_updates_and_expires() {
        let mut credentials = Credentials::from_header("a=1; b=2", "");
        assert!(credentials.apply_set_cookie("a=9; Path=/; Domain=.meituan.com; HttpOnly", 0));
        assert!(!credentials.apply_set_cookie("a=9; Path=/", 0), "没变化");
        assert!(credentials.apply_set_cookie("c=3; Max-Age=3600", 0));
        assert!(credentials.apply_set_cookie("b=; Max-Age=0", 0));
        assert!(credentials.apply_set_cookie("c=x; Expires=Thu, 01 Jan 1970 00:00:01 GMT", 5_000));
        assert_eq!(credentials.header(), "a=9");
        assert!(!credentials.apply_set_cookie("garbage", 0));
    }

    #[test]
    fn seal_roundtrip() {
        let credentials = Credentials::from_header("bsid=秘密; x=1", "Mozilla/5.0");
        let sealed = credentials.seal();
        assert!(
            !sealed.contains("bsid"),
            "存库的是密文/十六进制，不是明文 cookie"
        );
        assert_eq!(Credentials::unseal(&sealed), Some(credentials));
        assert_eq!(Credentials::unseal("zz"), None);
        assert_eq!(Credentials::unseal("abc"), None);
    }
}
