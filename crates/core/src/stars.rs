//! 星级：显示格式，以及按「几星」细筛（网页版没有，接口也不认；在网页的星级档位里拉回来后本地再筛）。
use crate::filter_group::filter_groups;
use crate::platform::Platform;

/// 星级显示：整数不带小数（1★），半星保留一位（2.5★）
#[must_use]
pub fn fmt_star(star: f32) -> String {
    if (star - star.round()).abs() < 1e-3 {
        format!("{}", star.round() as i32)
    } else {
        format!("{star:.1}")
    }
}

/// 这条评价算「几星」：半星归到低一档（2.5★ 算 2 星，3.5★ 算 3 星），0.5★ 算 1 星。
/// 这样美团的「中差评」正好是 1~3 星、「好评」正好是 4~5 星。
#[must_use]
pub fn star_bucket(star: f32) -> u8 {
    (star + 1e-4).floor().clamp(1.0, 5.0) as u8
}

/// 一个星级档位的分数范围（含两端）
#[derive(Debug, Clone, Copy)]
struct ScoreRange {
    low: f32,
    high: f32,
}

impl ScoreRange {
    fn contains(self, score: f32) -> bool {
        score >= self.low && score <= self.high
    }

    fn width(self) -> f32 {
        self.high - self.low
    }
}

/// 网页星级档位的分数范围（照网页说明：美团中差评 0.5~3.5、好评 4~5；点评差评 0.5~2、中评 2.5~3.5、好评 4~5）
fn band_range(platform: Platform, band: &str) -> ScoreRange {
    let (low, high) = match (platform, band) {
        (Platform::Meituan, "中差评") => (0.5, 3.5),
        (_, "好评") => (4.0, 5.0),
        (Platform::Dianping, "中评") => (2.5, 3.5),
        (Platform::Dianping, "差评") => (0.5, 2.0),
        _ => (0.5, 5.0),
    };
    ScoreRange { low, high }
}

/// 所有可能的分数（0.5 一档）
fn all_scores() -> impl Iterator<Item = f32> {
    (1..=10).map(|i| i as f32 * 0.5)
}

/// 网页的某个星级档位里可能出现哪些「几星」（界面上只给这些选）
pub fn stars_in_band(platform: Platform, band: &str) -> Vec<u8> {
    let range = band_range(platform, band);
    let mut stars: Vec<u8> = all_scores()
        .filter(|score| range.contains(*score))
        .map(star_bucket)
        .collect();
    stars.dedup();
    stars
}

/// 细筛时实际发给接口的星级档位：用户自己选了档位就照用；选的是「全部」，
/// 就挑一个**完整装下**所选星数的最窄档位（只看 1 星 → 发「中差评」），少翻很多页。
/// 一个星数跨两个档位时（点评的 2 星 = 2.0 差评 + 2.5 中评）只能发「全部」，不然会漏
#[must_use]
pub fn star_band_for(platform: Platform, band: &str, stars: &[u8]) -> String {
    let bands = filter_groups(platform)
        .into_iter()
        .find(|group| group.key == "starType")
        .map(|group| group.options)
        .unwrap_or_default();
    if stars.is_empty() || band != "全部" || !bands.contains(&band) {
        return band.to_string();
    }
    let wanted: Vec<f32> = all_scores()
        .filter(|score| stars.contains(&star_bucket(*score)))
        .collect();
    bands
        .into_iter()
        .filter(|candidate| *candidate != "全部")
        .filter(|candidate| {
            let range = band_range(platform, candidate);
            wanted.iter().all(|score| range.contains(*score))
        })
        .min_by(|a, b| {
            band_range(platform, a)
                .width()
                .total_cmp(&band_range(platform, b).width())
        })
        .unwrap_or("全部")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_bucket_rounds_half_down() {
        let got: Vec<u8> = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 0.0]
            .iter()
            .map(|s| star_bucket(*s))
            .collect();
        assert_eq!(got, [1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 1]);
    }

    #[test]
    fn stars_in_each_band() {
        let (mt, dp) = (Platform::Meituan, Platform::Dianping);
        assert_eq!(stars_in_band(mt, "全部"), [1, 2, 3, 4, 5]);
        assert_eq!(stars_in_band(mt, "中差评"), [1, 2, 3]);
        assert_eq!(stars_in_band(mt, "好评"), [4, 5]);
        assert_eq!(stars_in_band(dp, "差评"), [1, 2]);
        assert_eq!(stars_in_band(dp, "中评"), [2, 3], "2.5 归 2 星");
        assert_eq!(stars_in_band(dp, "好评"), [4, 5]);
    }

    #[test]
    fn band_for_picks_narrowest() {
        let mt = Platform::Meituan;
        let dp = Platform::Dianping;
        assert_eq!(star_band_for(mt, "全部", &[1]), "中差评");
        assert_eq!(star_band_for(mt, "全部", &[4, 5]), "好评");
        assert_eq!(star_band_for(mt, "全部", &[3, 4]), "全部", "跨档位只能全拉");
        assert_eq!(star_band_for(dp, "全部", &[1]), "差评");
        assert_eq!(star_band_for(dp, "全部", &[3]), "中评");
        assert_eq!(
            star_band_for(dp, "全部", &[2]),
            "全部",
            "点评 2 星 = 2.0 差评 + 2.5 中评，只发一个档位会漏"
        );
        assert_eq!(star_band_for(dp, "全部", &[4]), "好评");
        assert_eq!(star_band_for(dp, "全部", &[1, 3]), "全部");
        assert_eq!(star_band_for(dp, "中评", &[3]), "中评", "用户选的档位照用");
        assert_eq!(star_band_for(mt, "全部", &[]), "全部", "没细筛不改");
    }

    #[test]
    fn fmt_star_drops_trailing_zero() {
        assert_eq!(fmt_star(1.0), "1");
        assert_eq!(fmt_star(2.5), "2.5");
    }
}
