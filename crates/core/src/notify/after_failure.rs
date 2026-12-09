//! 发件失败后怎么办：各个发件箱共用的重试节奏。

/// 累计失败到这个次数就放弃
pub const MAX_ATTEMPTS: u32 = 5;

/// 一次发件失败之后的安排
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// 到这个时间（毫秒）再试
    RetryAt { next_at_ms: i64 },
    /// 不再发了
    GiveUp,
}

impl AfterFailure {
    /// `attempts` 是算上这次失败后的累计次数：等 1 / 5 / 15 / 15 分钟再试，第 5 次失败放弃
    #[must_use]
    pub fn for_attempt(attempts: u32, now_ms: i64) -> Self {
        if attempts >= MAX_ATTEMPTS {
            return Self::GiveUp;
        }
        let wait_minutes = match attempts {
            0 | 1 => 1,
            2 => 5,
            _ => 15,
        };
        Self::RetryAt {
            next_at_ms: now_ms + wait_minutes * 60_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_schedule_is_1_5_15_15_then_give_up() {
        const NOW: i64 = 1_800_000_000_000;
        let waits: Vec<AfterFailure> = (1..=4)
            .map(|attempts| AfterFailure::for_attempt(attempts, NOW))
            .collect();
        let expected: Vec<AfterFailure> = [1, 5, 15, 15]
            .into_iter()
            .map(|minutes| AfterFailure::RetryAt {
                next_at_ms: NOW + minutes * 60_000,
            })
            .collect();
        assert_eq!(waits, expected);
        assert_eq!(AfterFailure::for_attempt(5, NOW), AfterFailure::GiveUp);
        assert_eq!(AfterFailure::for_attempt(6, NOW), AfterFailure::GiveUp);
    }
}
