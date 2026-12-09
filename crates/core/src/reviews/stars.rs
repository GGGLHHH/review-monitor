//! 星级：显示格式，以及半星归到哪一档「几星」。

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
    fn fmt_star_drops_trailing_zero() {
        assert_eq!(fmt_star(1.0), "1");
        assert_eq!(fmt_star(2.5), "2.5");
    }
}
