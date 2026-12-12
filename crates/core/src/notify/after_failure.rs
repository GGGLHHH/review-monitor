//! 发件失败后怎么办：差评提醒一直重试到发出去，系统消息失败几次就放弃。

/// 系统消息累计失败到这个次数就放弃（差评提醒不放弃）
pub const MAX_ATTEMPTS: u32 = 5;

/// 差评提醒失败多次以后，每隔这么久（分钟）再试一次
const REVIEW_RETRY_MINUTES: i64 = 60;

/// 一次发件失败之后的安排
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// 到这个时间（毫秒）再试
    RetryAt { next_at_ms: i64 },
    /// 不再发了
    GiveUp,
}

impl AfterFailure {
    /// 系统消息（掉线、恢复、接口异常）：`attempts` 是算上这次失败后的累计次数，
    /// 等 1 / 5 / 15 / 15 分钟再试，第 5 次失败放弃（它们 30 分钟后本来也过期了）
    #[must_use]
    pub fn for_attempt(attempts: u32, now_ms: i64) -> Self {
        if attempts >= MAX_ATTEMPTS {
            return Self::GiveUp;
        }
        Self::retry_in(early_wait_minutes(attempts), now_ms)
    }

    /// 差评提醒：不放弃，漏掉一条差评比多试几次代价大。前 4 次等 1 / 5 / 15 / 15 分钟，之后每小时一次
    #[must_use]
    pub fn for_review_attempt(attempts: u32, now_ms: i64) -> Self {
        let wait_minutes = if attempts >= MAX_ATTEMPTS {
            REVIEW_RETRY_MINUTES
        } else {
            early_wait_minutes(attempts)
        };
        Self::retry_in(wait_minutes, now_ms)
    }

    fn retry_in(wait_minutes: i64, now_ms: i64) -> Self {
        Self::RetryAt {
            next_at_ms: now_ms + wait_minutes * 60_000,
        }
    }
}

/// 前几次失败后等多久（分钟）
fn early_wait_minutes(attempts: u32) -> i64 {
    match attempts {
        0 | 1 => 1,
        2 => 5,
        _ => 15,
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

    #[test]
    fn review_alerts_never_give_up() {
        const NOW: i64 = 1_800_000_000_000;
        let waits: Vec<AfterFailure> = (1..=7)
            .map(|attempts| AfterFailure::for_review_attempt(attempts, NOW))
            .collect();
        let expected: Vec<AfterFailure> = [1, 5, 15, 15, 60, 60, 60]
            .into_iter()
            .map(|minutes| AfterFailure::RetryAt {
                next_at_ms: NOW + minutes * 60_000,
            })
            .collect();
        assert_eq!(waits, expected, "前 4 次照旧，之后每小时一次，不放弃");
    }
}
