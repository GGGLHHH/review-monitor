//! 排查问题用的小工具：把错误打进日志、显示给人看。
use std::error::Error;
use std::fmt::Write as _;

/// 错误连同它的 source 链：「a：b：c」。端口的错误（比如 [`StoreError`](crate::monitoring::StoreError)）
/// 的 Display 只是一句概括，具体原因（比如 SQLite 的报错）在 source 里，打日志要带上
#[must_use]
pub fn error_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let _ = write!(text, "：{cause}");
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitoring::StoreError;

    #[test]
    fn error_chain_joins_sources() {
        let error = StoreError::Backend {
            source: "磁盘满了".into(),
        };
        assert_eq!(error_chain(&error), format!("{error}：磁盘满了"));
    }
}
