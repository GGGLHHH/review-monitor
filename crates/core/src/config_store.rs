//! 配置端口：配置存在哪、什么格式，由实现决定（rm-adapters 的 config.toml 版）。
use crate::config::{Config, LoadedConfig};
use std::error::Error;

pub trait ConfigStore: Send {
    /// 文件不存在 → 默认值；损坏或不合法 → 默认值 + 警告，原文件备份为 config.toml.bad
    fn load(&self) -> LoadedConfig;
    /// 先校验，再原子写入（临时文件 + 改名）
    fn save(&self, config: &Config) -> Result<(), ConfigError>;
}

/// 配置没有保存
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// 没通过 [`Config::validate`]，什么都没写
    #[error("{}", .problems.join("；"))]
    Invalid { problems: Vec<String> },
    #[error("写配置文件失败：{source}")]
    Storage {
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
}
