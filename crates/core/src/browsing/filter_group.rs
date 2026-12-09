//! 评价浏览的筛选：按经营宝网页版的筛选条件查评价列表（只读），给应用自己的评价页用。
//!
//! 筛选项和取值照网页版评价管理页（2026-11-13 核对 `evaluation.*.js`）：
//! 网页把每组筛选的 `filterKey = 选中的值` 原样放进列表请求体，时间范围另算成 `startTime / endTime`
//!（见 [`FeedbackQuery`](super::FeedbackQuery)）。
//! 网页的选项本来由 `getTagsNew` 下发，但那个接口直连会被网关 403（要页面签名），所以这里写死；
//! 网页改版改了选项名时，改 [`filter_groups`] 即可。
use crate::reviews::Platform;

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
