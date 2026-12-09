//! 评价页的一页评价：解析列表接口的响应，取出展示要用的全部字段。
use crate::feedback::{Feedback, ReplyItem};
use crate::parse_error::ParseError;
use crate::platform::Platform;
use crate::review_key::ReviewKey;
use crate::text::clean_text;
use chrono::{DateTime, Datelike, Local, TimeZone};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct FeedbackPage {
    pub total: u32,
    pub items: Vec<Feedback>,
}

impl FeedbackPage {
    /// 从列表接口的响应正文解析出一页。now 用来决定时间要不要带年份
    pub fn from_json(
        platform: Platform,
        body: &str,
        now: DateTime<Local>,
    ) -> Result<Self, ParseError> {
        let value: Value = serde_json::from_str(body).map_err(|_| ParseError::Json)?;
        let inner = value
            .get("data")
            .and_then(|data| data.get("data"))
            .ok_or(ParseError::Shape("data.data"))?;
        let total = inner.get("total").and_then(Value::as_u64).unwrap_or(0) as u32;
        let list = match inner.get("feedbacks") {
            Some(Value::Array(items)) => items.as_slice(),
            Some(Value::Null) | None => &[][..],
            _ => return Err(ParseError::Shape("data.data.feedbacks")),
        };
        let mut items = Vec::with_capacity(list.len());
        for feedback in list {
            items.push(feedback_from_json(platform, feedback, now)?);
        }
        Ok(Self { total, items })
    }
}

fn feedback_from_json(
    platform: Platform,
    feedback: &Value,
    now: DateTime<Local>,
) -> Result<Feedback, ParseError> {
    let feedback_id = feedback
        .get("feedbackId")
        .and_then(Value::as_i64)
        .ok_or(ParseError::Shape("feedbackId"))?;
    let star = feedback
        .get("accurateScore")
        .and_then(Value::as_f64)
        .or_else(|| feedback.get("score").and_then(Value::as_f64))
        .unwrap_or(0.0) as f32;
    let anonymous = feedback
        .get("anonymous")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let user_name = Some(string_field(feedback, "userName"))
        .filter(|name| !name.is_empty() && !anonymous)
        .unwrap_or_else(|| "匿名用户".into());
    let sub_scores = feedback
        .get("subScoreList")
        .and_then(Value::as_array)
        .map(|items| sub_scores_text(items))
        .unwrap_or_default();
    let pictures = feedback
        .get("pictures")
        .and_then(Value::as_array)
        .map(|items| PictureUrls::from_json(items))
        .unwrap_or_default();
    let video_count = feedback
        .get("videos")
        .and_then(Value::as_array)
        .map_or(0, |items| items.len() as u32);
    let mut replies = Vec::new();
    collect_replies(feedback.get("merchantReplyList"), now, &mut replies);
    collect_replies(feedback.get("userReplyList"), now, &mut replies);
    let replied =
        integer_field(feedback, "replyCount") > 0 || replies.iter().any(|r| r.from_merchant);
    let key = ReviewKey {
        platform,
        feedback_id,
    };
    Ok(Feedback {
        key: key.to_string(),
        platform,
        feedback_id,
        user_name,
        star,
        sub_scores,
        time: fmt_time(integer_field(feedback, "addTime"), now),
        content: clean_text(&string_field(feedback, "content")),
        pictures: pictures.thumbnails,
        pictures_full: pictures.full_size,
        video_count,
        source: string_field(feedback, "sourceDesc"),
        deal_name: string_field(feedback, "dealName"),
        returned_customer: feedback
            .get("returnedCustomer")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        replied,
        replies,
    })
}

/// 子评分：「口味 5.0 · 服务 5.0」
fn sub_scores_text(items: &[Value]) -> String {
    let parts: Vec<String> = items
        .iter()
        .filter_map(|item| {
            let name = string_field(item, "name");
            let score = item
                .get("score")
                .map(|value| {
                    value
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| value.to_string())
                })
                .unwrap_or_default();
            (!name.is_empty() && !score.is_empty()).then(|| format!("{name} {score}"))
        })
        .collect();
    parts.join(" · ")
}

/// 一条评价的图片地址：缩略图和大图一一对应
#[derive(Default)]
struct PictureUrls {
    thumbnails: Vec<String>,
    full_size: Vec<String>,
}

impl PictureUrls {
    /// 每张图取一对地址：列表里显示缩略图（thumbUrl），点开看大图（url / bigUrl）；缺哪个就用另一个顶上
    fn from_json(items: &[Value]) -> Self {
        let pick = |item: &Value, keys: &[&str]| -> Option<String> {
            item.as_str().map(String::from).or_else(|| {
                keys.iter().find_map(|key| {
                    item.get(*key)
                        .and_then(Value::as_str)
                        .filter(|url| !url.is_empty())
                        .map(String::from)
                })
            })
        };
        let (thumbnails, full_size) = items
            .iter()
            .filter_map(|item| {
                let thumb = pick(item, &["thumbUrl", "url", "bigUrl"])?;
                let full =
                    pick(item, &["bigUrl", "url", "thumbUrl"]).unwrap_or_else(|| thumb.clone());
                Some((https(&thumb), https(&full)))
            })
            .unzip();
        Self {
            thumbnails,
            full_size,
        }
    }
}

/// 发布时间：今年的只写月日
fn fmt_time(millis: i64, now: DateTime<Local>) -> String {
    match Local.timestamp_millis_opt(millis).single() {
        Some(time) if time.year() == now.year() => time.format("%m-%d %H:%M").to_string(),
        Some(time) => time.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

fn string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// 整数字段，接口有时给数字、有时给字符串
fn integer_field(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(|field| {
            field
                .as_i64()
                .or_else(|| field.as_str().and_then(|text| text.parse().ok()))
        })
        .unwrap_or(0)
}

/// 美团的图片地址给的是 `http://`（点评是 https），安卓默认不让走明文 http；美团图床 https 也能取（2026-11-13 实测）
fn https(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("http://") {
        format!("https://{rest}")
    } else if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_string()
    }
}

/// 回复列表可能是树（children）：按出现顺序摊平
fn collect_replies(list: Option<&Value>, now: DateTime<Local>, out: &mut Vec<ReplyItem>) {
    let Some(Value::Array(items)) = list else {
        return;
    };
    for item in items {
        let content = clean_text(&string_field(item, "content"));
        let from_merchant = !item
            .get("isUserReply")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let reply_id = integer_field(item, "replyId");
        let seen = out
            .iter()
            .any(|reply| reply.reply_id == reply_id && reply_id != 0);
        if !content.is_empty() && !seen {
            let time = Some(string_field(item, "replyTimeStr"))
                .filter(|time| !time.is_empty())
                .unwrap_or_else(|| fmt_time(integer_field(item, "replyTime"), now));
            let name = Some(string_field(item, "userName"))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| {
                    if from_merchant {
                        "商家".into()
                    } else {
                        "用户".into()
                    }
                });
            out.push(ReplyItem {
                reply_id,
                follow_id: integer_field(item, "followId"),
                from_merchant,
                name,
                content,
                time,
            });
        }
        collect_replies(item.get("children"), now, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::{env, fs};

    fn at(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Local> {
        Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(year, month, day)
                    .unwrap()
                    .and_hms_opt(hour, 0, 0)
                    .unwrap(),
            )
            .unwrap()
    }

    #[test]
    fn parse_page_with_replies() {
        let now = at(2026, 11, 13, 15);
        let ms = at(2026, 11, 10, 19).timestamp_millis();
        let body = serde_json::json!({"data": {"data": {"total": 41, "hasMore": true, "feedbacks": [
            {"feedbackId": 1, "addTime": ms, "accurateScore": 2.5, "score": 2, "anonymous": false, "userName": "小王",
             "content": "<img src=\"x\">菜凉了", "subScoreList": [{"name": "口味", "score": "2.0"}, {"name": "服务", "score": "3.0"}],
             "pictures": ["https://p/1.jpg", {"thumbUrl": "http://p/2s.jpg", "url": "http://p/2.jpg"}], "videos": [{}], "sourceDesc": "消费后评价",
             "returnedCustomer": true, "replyCount": 1,
             "merchantReplyList": [{"replyId": 9, "followId": 0, "isUserReply": false, "userName": "商家", "content": "抱歉", "replyTimeStr": "11/10 20:20",
                 "children": [{"replyId": 10, "followId": 9, "isUserReply": true, "userName": "小王", "content": "好吧", "replyTime": ms}]}],
             "userReplyList": []},
            {"feedbackId": 2, "addTime": 1_600_000_000_000i64, "score": 1, "anonymous": true, "userName": "x", "content": "", "replyCount": 0,
             "merchantReplyList": [], "subScoreList": null}
        ]}}}).to_string();
        let page = FeedbackPage::from_json(Platform::Dianping, &body, now).unwrap();
        assert_eq!(page.total, 41);
        let first = &page.items[0];
        assert_eq!(
            (
                first.key.as_str(),
                first.star,
                first.content.as_str(),
                first.user_name.as_str()
            ),
            ("dp:1", 2.5, "菜凉了", "小王")
        );
        assert_eq!(first.sub_scores, "口味 2.0 · 服务 3.0");
        assert_eq!(
            (
                first.pictures.len(),
                first.video_count,
                first.returned_customer,
                first.replied
            ),
            (2, 1, true, true)
        );
        assert_eq!(
            first.pictures[1], "https://p/2s.jpg",
            "优先缩略图，http 升成 https"
        );
        assert_eq!(
            first.pictures_full,
            ["https://p/1.jpg", "https://p/2.jpg"],
            "大图和缩略图一一对应"
        );
        assert_eq!(first.time, "11-10 19:00");
        assert_eq!(first.replies.len(), 2);
        assert!(first.replies[0].from_merchant && !first.replies[1].from_merchant);
        assert_eq!(
            (first.replies[1].follow_id, first.replies[1].time.as_str()),
            (9, "11-10 19:00")
        );
        let second = &page.items[1];
        assert_eq!(
            (second.user_name.as_str(), second.star, second.replied),
            ("匿名用户", 1.0, false)
        );
        assert!(second.time.starts_with("2020-"), "往年的带年份");
    }

    /// 拿真实接口返回核对解析：`RM_BROWSE_SAMPLES=mt:a.json;dp:b.json cargo test -p rm-core real_samples -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_samples() {
        let list = env::var("RM_BROWSE_SAMPLES").expect("设置 RM_BROWSE_SAMPLES");
        for item in list.split(';') {
            let (prefix, path) = item.split_once(':').unwrap();
            let platform = if prefix == "mt" {
                Platform::Meituan
            } else {
                Platform::Dianping
            };
            let body = fs::read_to_string(path).unwrap();
            let page = FeedbackPage::from_json(platform, &body, Local::now()).unwrap();
            println!("{path}: total {} 本页 {}", page.total, page.items.len());
            let first_three = page.items.iter().take(3);
            for feedback in first_three {
                println!(
                    "  {} {}★ {} 图{} 回复{}条 子评分[{}] 内容{}字",
                    feedback.key,
                    feedback.star,
                    feedback.time,
                    feedback.pictures.len(),
                    feedback.replies.len(),
                    feedback.sub_scores,
                    feedback.content.chars().count()
                );
            }
        }
    }
}
