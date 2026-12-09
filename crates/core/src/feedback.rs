//! 评价页（浏览）里的一条评价，比轮询用的 [`Review`](crate::reviews::Review) 多了图片、子评分、回复等展示用的字段。
use crate::reviews::Platform;

/// 评价下面的一条回复（商家回复，或用户的追评 / 回复）
#[derive(Debug, Clone, PartialEq)]
pub struct ReplyItem {
    pub reply_id: i64,
    /// 这条是回给哪条回复的（0 表示直接回评价）
    pub follow_id: i64,
    pub from_merchant: bool,
    pub name: String,
    pub content: String,
    pub time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Feedback {
    pub key: String,
    pub platform: Platform,
    pub feedback_id: i64,
    /// 匿名用户显示「匿名用户」
    pub user_name: String,
    pub star: f32,
    /// 「口味 5.0 · 服务 5.0」，没有为空
    pub sub_scores: String,
    pub time: String,
    pub content: String,
    /// 图片缩略图地址（公开 CDN，不用 cookie）
    pub pictures: Vec<String>,
    /// 同一组图片的大图地址（和 pictures 一一对应），点开放大时用
    pub pictures_full: Vec<String>,
    pub video_count: u32,
    pub source: String,
    pub deal_name: String,
    pub returned_customer: bool,
    pub replied: bool,
    pub replies: Vec<ReplyItem>,
}
