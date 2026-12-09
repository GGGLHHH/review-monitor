//! Windows 的 DPAPI：加密结果只有当前 Windows 用户能解开。
#![expect(unsafe_code, reason = "Windows 的 DPAPI 只能经 FFI 调")]
use std::slice;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::Error;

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

pub(crate) fn protect(data: &[u8]) -> Result<Vec<u8>, Error> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input 借用 data，调用期间 data 一直活着且系统只读它；out 是本地变量，由系统写入
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    }?;
    Ok(take(out))
}

/// 解不开（换了 Windows 用户、数据损坏）返回 None
pub(crate) fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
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
