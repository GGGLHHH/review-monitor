//! 轮询节奏：间隔 ± 抖动、失败退避。查询时间窗口见 [`TimeRange::poll_window`](crate::time_range::TimeRange::poll_window)。
use rand::Rng;
use std::time::Duration;

/// 下一轮等待：interval × (1 ± jitter%)
pub fn next_delay(interval_min: u32, jitter_pct: u32, rng: &mut impl Rng) -> Duration {
    let base = interval_min as f64 * 60.0;
    let jitter = (jitter_pct.min(100) as f64) / 100.0;
    let factor = if jitter > 0.0 {
        rng.random_range(1.0 - jitter..=1.0 + jitter)
    } else {
        1.0
    };
    Duration::from_secs_f64((base * factor).max(30.0))
}

/// 连续失败 n 次后的等待：min(interval × 2^n, 60 分钟)
#[must_use]
pub fn backoff(consecutive_failures: u32, interval_min: u32) -> Duration {
    let minutes = (interval_min as u64).saturating_mul(1u64 << consecutive_failures.min(10));
    Duration::from_secs(minutes.min(60) * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_within_bounds() {
        let mut rng = rand::rng();
        for _ in 0..1000 {
            let delay = next_delay(10, 20, &mut rng).as_secs_f64();
            assert!((480.0..=720.0).contains(&delay), "{delay}");
        }
        assert_eq!(next_delay(10, 0, &mut rng), Duration::from_secs(600));
    }

    #[test]
    fn backoff_caps_at_60() {
        assert_eq!(backoff(1, 10), Duration::from_secs(20 * 60));
        assert_eq!(backoff(3, 10), Duration::from_secs(60 * 60));
        assert_eq!(backoff(30, 10), Duration::from_secs(60 * 60));
    }
}
