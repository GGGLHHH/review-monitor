//! 程序的数据目录。
use std::path::PathBuf;
use std::{env, fs};

/// %APPDATA%\review-monitor\ 下的各个路径
pub struct Paths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub db: PathBuf,
    pub webview: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    /// 算出各个路径，目录不存在就创建
    pub fn try_new() -> anyhow::Result<Self> {
        let base = env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let root = base.join("review-monitor");
        let paths = Self {
            config: root.join("config.toml"),
            db: root.join("data.db"),
            webview: root.join("webview"),
            logs: root.join("logs"),
            root,
        };
        for directory in [&paths.root, &paths.webview, &paths.logs] {
            fs::create_dir_all(directory)?;
        }
        Ok(paths)
    }
}
