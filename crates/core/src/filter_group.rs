//! 评价浏览的筛选：按经营宝网页版的筛选条件查评价列表（只读），给应用自己的评价页用。
//!
//! 筛选项和取值照网页版评价管理页（2026-11-13 核对 `evaluation.*.js`）：
//! 网页把每组筛选的 `filterKey = 选中的值` 原样放进列表请求体，时间范围另算成 `startTime / endTime`。
//! 网页的选项本来由 `getTagsNew` 下发，但那个接口直连会被网关 403（要页面签名），所以这里写死；
//! 网页改版改了选项名时，改 [`filter_groups`] 即可。
use crate::platform::Platform;
use crate::time_range::TimeRange;
use chrono::{DateTime, Local};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// 一组筛选（如「回复状态」），options 里的字符串就是发给接口的值
#[derive(Debug, Clone, PartialEq)]
pub struct FilterGroup {
    pub key: &'static str,
    pub label: &'static str,
    pub options: Vec<&'static str>,
    pub default: &'static str,
}

impl FilterGroup {
    fn new(
        key: &'static str,
        label: &'static str,
        options: &[&'static str],
        default: &'static str,
    ) -> Self {
        Self {
            key,
            label,
            options: options.to_vec(),
            default,
        }
    }
}

/// 该平台网页版上能选的筛选（顺序即网页上的顺序）。美团的「用户」只有「全部」，不显示
#[must_use]
pub fn filter_groups(platform: Platform) -> Vec<FilterGroup> {
    let reply = FilterGroup::new(
        "replyType",
        "回复状态",
        &["全部", "未回复", "已回复"],
        "未回复",
    );
    let time = FilterGroup::new("timeType", "时间", &["近7天", "近30天", "全部"], "近30天");
    match platform {
        Platform::Meituan => vec![
            reply,
            FilterGroup::new("starType", "星级", &["全部", "中差评", "好评"], "全部"),
            FilterGroup::new("sourceType", "来源", &["全部", "消费后评价"], "全部"),
            time,
        ],
        Platform::Dianping => vec![
            reply,
            FilterGroup::new(
                "starType",
                "星级",
                &["全部", "好评", "中评", "差评"],
                "全部",
            ),
            FilterGroup::new(
                "sourceType",
                "来源",
                &["全部", "免费试评价", "打卡后评价", "消费后评价"],
                "全部",
            ),
            FilterGroup::new(
                "userType",
                "用户",
                &["全部", "回头客", "当地人", "游客"],
                "全部",
            ),
            time,
        ],
    }
}

/// 列表请求体。`picked` 里没给或不认识的值按默认；平台上没有的组（美团的用户）也照网页发「全部」
pub fn list_body(
    platform: Platform,
    poi_id: &str,
    page_no: u32,
    page_size: u32,
    picked: &BTreeMap<String, String>,
    now: DateTime<Local>,
) -> String {
    let mut body = Map::new();
    for key in ["replyType", "starType", "sourceType", "userType"] {
        body.insert(key.into(), "全部".into());
    }
    body.insert("timeType".into(), "近30天".into());
    for group in filter_groups(platform) {
        let value = picked
            .get(group.key)
            .map(String::as_str)
            .filter(|value| group.options.contains(value))
            .unwrap_or(group.default);
        body.insert(group.key.into(), value.into());
    }
    let range = TimeRange::for_time_type(body["timeType"].as_str().unwrap_or(""), now);
    body.insert("pageNo".into(), page_no.max(1).into());
    body.insert("pageSize".into(), page_size.into());
    body.insert("poiId".into(), poi_id.into());
    body.insert("startTime".into(), range.start_ms.into());
    body.insert("endTime".into(), range.end_ms.into());
    Value::Object(body).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};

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
    fn groups_match_web() {
        let mt = filter_groups(Platform::Meituan);
        let mt_keys: Vec<&str> = mt.iter().map(|g| g.key).collect();
        assert_eq!(mt_keys, ["replyType", "starType", "sourceType", "timeType"]);
        assert!(mt[1].options.contains(&"中差评"));
        let dp = filter_groups(Platform::Dianping);
        assert_eq!(dp.len(), 5);
        assert_eq!(dp[3].options, ["全部", "回头客", "当地人", "游客"]);
        let all_groups = mt.iter().chain(&dp);
        for group in all_groups {
            assert!(
                group.options.contains(&group.default),
                "{} 的默认值要在选项里",
                group.key
            );
        }
    }

    #[test]
    fn body_uses_picked_or_default() {
        let now = at(2026, 11, 13, 15);
        let mut picked = BTreeMap::new();
        picked.insert("starType".to_string(), "差评".to_string());
        picked.insert("userType".to_string(), "回头客".to_string());
        picked.insert("timeType".to_string(), "全部".to_string());
        let dp: Value =
            serde_json::from_str(&list_body(Platform::Dianping, "72", 2, 20, &picked, now))
                .unwrap();
        assert_eq!(
            (
                dp["starType"].as_str(),
                dp["userType"].as_str(),
                dp["replyType"].as_str()
            ),
            (Some("差评"), Some("回头客"), Some("未回复"))
        );
        assert_eq!(
            (
                dp["pageNo"].as_u64(),
                dp["poiId"].as_str(),
                dp["startTime"].as_i64()
            ),
            (Some(2), Some("72"), Some(-1))
        );
        // 美团没有「差评」这个值、也没有用户筛选：按默认，用户发「全部」
        let mt: Value =
            serde_json::from_str(&list_body(Platform::Meituan, "72", 0, 20, &picked, now)).unwrap();
        assert_eq!(
            (
                mt["starType"].as_str(),
                mt["userType"].as_str(),
                mt["pageNo"].as_u64()
            ),
            (Some("全部"), Some("全部"), Some(1))
        );
    }
}
