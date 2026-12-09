//! 差评判定规则（由配置的 `[rules]` 段得来）。
use crate::platform::Platform;
use crate::review::Review;

#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    pub meituan_max_star: f32,
    pub dianping_max_star: f32,
    pub platforms: Vec<Platform>,
    pub only_unreplied: bool,
}

impl Rules {
    #[must_use]
    pub fn max_star(&self, platform: Platform) -> f32 {
        match platform {
            Platform::Meituan => self.meituan_max_star,
            Platform::Dianping => self.dianping_max_star,
        }
    }

    #[must_use]
    pub fn is_bad(&self, review: &Review) -> bool {
        self.platforms.contains(&review.platform)
            && review.star <= self.max_star(review.platform) + 1e-4
            && !(self.only_unreplied && review.replied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_key::ReviewKey;
    use chrono::Local;

    /// 一条没回复过的评价
    fn review(platform: Platform, star: f32) -> Review {
        Review {
            key: ReviewKey {
                platform,
                feedback_id: 1,
            }
            .to_string(),
            platform,
            feedback_id: 1,
            add_time: Local::now(),
            star,
            content: String::new(),
            replied: false,
            source: String::new(),
            poi_name: String::new(),
            user_name: String::new(),
        }
    }
    fn replied(platform: Platform, star: f32) -> Review {
        Review {
            replied: true,
            ..review(platform, star)
        }
    }
    fn rules() -> Rules {
        Rules {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
        }
    }

    #[test]
    fn threshold_boundary() {
        assert!(rules().is_bad(&review(Platform::Meituan, 3.5)));
        assert!(!rules().is_bad(&review(Platform::Meituan, 3.6)));
        let strict = Rules {
            dianping_max_star: 2.0,
            ..rules()
        };
        assert!(
            !strict.is_bad(&review(Platform::Dianping, 2.5)),
            "平台阈值独立"
        );
    }

    #[test]
    fn platform_disabled() {
        let meituan_only = Rules {
            platforms: vec![Platform::Meituan],
            ..rules()
        };
        assert!(!meituan_only.is_bad(&review(Platform::Dianping, 1.0)));
    }

    #[test]
    fn only_unreplied() {
        let unreplied_only = Rules {
            only_unreplied: true,
            ..rules()
        };
        assert!(!unreplied_only.is_bad(&replied(Platform::Meituan, 1.0)));
        assert!(unreplied_only.is_bad(&review(Platform::Meituan, 1.0)));
    }
}
