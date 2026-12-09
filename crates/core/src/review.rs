//! 列表接口里的一条评价（已清洗），也是数据库 reviews 表里的一行。
use crate::platform::Platform;
use chrono::{DateTime, Local};

/// 一条评价（已清洗）
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    /// 去重键：`mt:<feedbackId>` / `dp:<feedbackId>`，由 [`ReviewKey`](crate::review_key::ReviewKey) 格式化而来。
    /// 存成字符串是因为数据库里存的就是它
    pub key: String,
    pub platform: Platform,
    pub feedback_id: i64,
    pub add_time: DateTime<Local>,
    pub star: f32,
    pub content: String,
    pub replied: bool,
    pub source: String,
    pub poi_name: String,
    pub user_name: String,
}
