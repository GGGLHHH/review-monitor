//! 评价页的一次查询：网页版的五组筛选、时间范围，加上网页版没有的「只看几星」。
use super::feedback::Feedback;
use super::filter_group::filter_groups;
use super::star_band::star_band_for;
use crate::reviews::{Platform, TimeRange, star_bucket};
use chrono::{DateTime, Local};
use std::collections::BTreeMap;

/// 网页版每次都发的筛选键（时间另有默认）；平台上没有的组（美团的用户）也照网页发「全部」
const ALWAYS_SENT: [&str; 4] = ["replyType", "starType", "sourceType", "userType"];

#[derive(Debug, Clone, PartialEq)]
pub struct FeedbackQuery {
    pub platform: Platform,
    /// 从 1 开始
    pub page: u32,
    pub page_size: u32,
    /// replyType / starType / sourceType / userType / timeType 五个键都有值（平台没有的组照网页发「全部」）
    pub filters: BTreeMap<&'static str, String>,
    pub time_range: TimeRange,
    /// 只看这几星；已排序、去重、只留 1..=5；空 = 不细筛
    pub stars: Vec<u8>,
}

impl FeedbackQuery {
    /// 按界面上的选择拼一次查询。`picked` 里没给或不认识的值按默认；
    /// 细筛了星数而星级档位选的是「全部」时，换成完整装下这些星数的最窄档位（见 [`star_band_for`]）
    #[must_use]
    pub fn from_selection(
        platform: Platform,
        page: u32,
        page_size: u32,
        picked: &BTreeMap<String, String>,
        stars: &[u8],
        now: DateTime<Local>,
    ) -> Self {
        let mut stars = stars.to_vec();
        stars.sort_unstable();
        stars.dedup();
        stars.retain(|star| (1..=5).contains(star));
        let mut picked = picked.clone();
        let band = picked
            .get("starType")
            .cloned()
            .unwrap_or_else(|| "全部".into());
        picked.insert("starType".into(), star_band_for(platform, &band, &stars));
        let mut filters: BTreeMap<&'static str, String> = ALWAYS_SENT
            .into_iter()
            .map(|key| (key, "全部".to_string()))
            .collect();
        filters.insert("timeType", "近30天".into());
        for group in filter_groups(platform) {
            let value = picked
                .get(group.key)
                .map(String::as_str)
                .filter(|value| group.options.contains(value))
                .unwrap_or(group.default);
            filters.insert(group.key, value.to_string());
        }
        let time_type = filters.get("timeType").map_or("", String::as_str);
        let time_range = TimeRange::for_time_type(time_type, now);
        Self {
            platform,
            page: page.max(1),
            page_size,
            filters,
            time_range,
            stars,
        }
    }

    /// 这条评价是不是要显示（细筛的星数里有它，或者没细筛）
    #[must_use]
    pub fn keeps(&self, feedback: &Feedback) -> bool {
        self.stars.is_empty() || self.stars.contains(&star_bucket(feedback.star))
    }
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

    fn feedback(star: f32) -> Feedback {
        Feedback {
            key: "mt:1".into(),
            platform: Platform::Meituan,
            feedback_id: 1,
            user_name: String::new(),
            star,
            sub_scores: String::new(),
            time: String::new(),
            content: String::new(),
            pictures: Vec::new(),
            pictures_full: Vec::new(),
            video_count: 0,
            source: String::new(),
            deal_name: String::new(),
            returned_customer: false,
            replied: false,
            replies: Vec::new(),
        }
    }

    #[test]
    fn from_selection_uses_picked_or_default() {
        let now = at(2026, 11, 13, 15);
        let mut picked = BTreeMap::new();
        picked.insert("starType".to_string(), "差评".to_string());
        picked.insert("userType".to_string(), "回头客".to_string());
        picked.insert("timeType".to_string(), "全部".to_string());
        let dp = FeedbackQuery::from_selection(Platform::Dianping, 2, 20, &picked, &[], now);
        let keys: Vec<&str> = dp.filters.keys().copied().collect();
        assert_eq!(
            keys,
            [
                "replyType",
                "sourceType",
                "starType",
                "timeType",
                "userType"
            ]
        );
        assert_eq!(
            (
                dp.filters["starType"].as_str(),
                dp.filters["userType"].as_str(),
                dp.filters["replyType"].as_str()
            ),
            ("差评", "回头客", "未回复")
        );
        assert_eq!((dp.page, dp.page_size), (2, 20));
        assert_eq!(dp.time_range, TimeRange::ALL);
        // 美团没有「差评」这个值、也没有用户筛选：按默认，用户发「全部」
        let mt = FeedbackQuery::from_selection(Platform::Meituan, 0, 20, &picked, &[], now);
        assert_eq!(
            (
                mt.filters["starType"].as_str(),
                mt.filters["userType"].as_str(),
                mt.page
            ),
            ("全部", "全部", 1)
        );
        let default_time =
            FeedbackQuery::from_selection(Platform::Meituan, 1, 20, &BTreeMap::new(), &[], now);
        assert_eq!(default_time.filters["timeType"], "近30天");
        assert_eq!(
            default_time.time_range,
            TimeRange::for_time_type("近30天", now)
        );
    }

    #[test]
    fn keeps_only_selected_stars() {
        let now = at(2026, 11, 13, 15);
        let query = FeedbackQuery::from_selection(
            Platform::Meituan,
            1,
            20,
            &BTreeMap::new(),
            &[3, 1, 1, 9],
            now,
        );
        assert_eq!(query.stars, [1, 3], "排序、去重、只留 1~5");
        assert_eq!(
            query.filters["starType"], "中差评",
            "按所选星数挑最窄的档位"
        );
        assert!(query.keeps(&feedback(1.0)));
        assert!(query.keeps(&feedback(3.5)), "3.5 算 3 星");
        assert!(!query.keeps(&feedback(2.5)), "2.5 算 2 星");
        assert!(!query.keeps(&feedback(5.0)));
        let all =
            FeedbackQuery::from_selection(Platform::Meituan, 1, 20, &BTreeMap::new(), &[], now);
        assert!(all.keeps(&feedback(5.0)), "没细筛全留");
    }
}
