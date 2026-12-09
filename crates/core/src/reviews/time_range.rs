//! 列表接口的查询时间范围（`startTime` / `endTime`，毫秒）。
use chrono::{DateTime, Days, Local, NaiveDate, TimeZone};

/// 一个时间范围 [start_ms, end_ms]。网页版用 -1 / -1 表示「全部」，见 [`TimeRange::ALL`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl TimeRange {
    /// 不限时间（照网页版发 -1 / -1）
    pub const ALL: TimeRange = TimeRange {
        start_ms: -1,
        end_ms: -1,
    };

    /// 本轮轮询的查询窗口：从上次成功往前多看 overlap_min 分钟；从没成功过就回看 first_lookback_h 小时
    #[must_use]
    pub fn poll_window(
        last_success_ms: Option<i64>,
        now_ms: i64,
        overlap_min: u32,
        first_lookback_h: u32,
    ) -> Self {
        let start_ms = match last_success_ms {
            Some(last) => last.min(now_ms) - overlap_min as i64 * 60_000,
            None => now_ms - first_lookback_h as i64 * 3_600_000,
        };
        Self {
            start_ms,
            end_ms: now_ms,
        }
    }

    /// 网页版「时间」筛选的换算：近7天 = 6 天前 0 点 ~ 今天 24 点；近30天 = 29 天前 0 点起；全部 = -1 / -1
    #[must_use]
    pub fn for_time_type(time_type: &str, now: DateTime<Local>) -> Self {
        let days_back = match time_type {
            "近7天" => 6,
            "近30天" => 29,
            _ => return Self::ALL,
        };
        let millis_at = |date: NaiveDate, hour, minute, second, milli| {
            let time = date
                .and_hms_milli_opt(hour, minute, second, milli)
                .unwrap_or_default();
            Local
                .from_local_datetime(&time)
                .earliest()
                .map_or(-1, |t| t.timestamp_millis())
        };
        let today = now.date_naive();
        let start = today
            .checked_sub_days(Days::new(days_back))
            .unwrap_or(today);
        Self {
            start_ms: millis_at(start, 0, 0, 0, 0),
            end_ms: millis_at(today, 23, 59, 59, 999),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn window_first_run() {
        let now = 1_800_000_000_000;
        assert_eq!(
            TimeRange::poll_window(None, now, 120, 48),
            TimeRange {
                start_ms: now - 48 * 3_600_000,
                end_ms: now
            }
        );
    }

    #[test]
    fn window_overlap() {
        let now = 1_800_000_000_000;
        let last = now - 600_000;
        assert_eq!(
            TimeRange::poll_window(Some(last), now, 120, 48),
            TimeRange {
                start_ms: last - 120 * 60_000,
                end_ms: now
            }
        );
    }

    #[test]
    fn time_range_like_web() {
        let now = at(2026, 11, 13, 15);
        let week = TimeRange::for_time_type("近7天", now);
        assert_eq!(week.start_ms, at(2026, 11, 7, 0).timestamp_millis());
        assert_eq!(week.end_ms, at(2026, 11, 14, 0).timestamp_millis() - 1);
        assert_eq!(
            TimeRange::for_time_type("近30天", now).start_ms,
            at(2026, 10, 15, 0).timestamp_millis()
        );
        assert_eq!(
            TimeRange::for_time_type("全部", now),
            TimeRange {
                start_ms: -1,
                end_ms: -1
            }
        );
    }
}
