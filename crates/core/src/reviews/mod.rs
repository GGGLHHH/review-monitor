//! 评价：平台、评价本身、去重键、差评规则、星级、时间窗。
mod platform;
mod review;
mod review_key;
mod rules;
mod stars;
mod time_range;

pub use platform::Platform;
pub use review::Review;
pub use review_key::{InvalidReviewKey, ReviewKey};
pub use rules::Rules;
pub use stars::{fmt_star, star_band_for, star_bucket, stars_in_band};
pub use time_range::TimeRange;
