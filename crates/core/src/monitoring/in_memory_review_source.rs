//! 评价来源的内存实现。
use super::cookie_update::CookieUpdate;
use super::credentials::Credentials;
use super::poller::PAGE_SIZE;
use super::review_source::{
    RequestId, ReviewPage, ReviewSource, SourceData, SourceError, SourceReply, SourceRequest,
};
use super::store_id::StoreId;
use crate::reviews::{Platform, Review, TimeRange};
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard};

/// 内存里的评价来源：按预置的登录状态、门店、评价回答，可以注入错误、模拟不回音。
///
/// 默认未登录、无门店、无评价。克隆出的句柄共享同一份状态（`Arc`）：一份交给 Poller，
/// 一份留在测试里改预置、看发过哪些请求。持锁时 panic 过（锁中毒）之后，所有方法都会 panic。
#[derive(Clone, Default)]
pub struct InMemoryReviewSource {
    data: Arc<Mutex<Data>>,
}

/// 收到过的一个请求
#[derive(Debug, Clone, PartialEq)]
pub struct SubmittedRequest {
    pub id: RequestId,
    pub request: SourceRequest,
    pub credentials: Credentials,
}

#[derive(Default)]
struct Data {
    logged_in: bool,
    stores: Vec<StoreId>,
    reviews: Vec<Review>,
    /// 注入的错，先进先出，每个只用一次
    failures: VecDeque<SourceError>,
    /// 挂在下一个回音上的续发 cookie
    cookie_updates: Vec<CookieUpdate>,
    /// 收下请求但不回音（模拟超时）
    silent: bool,
    submitted: Vec<SubmittedRequest>,
    /// 算好了、等 drain 取走的回音
    replies: Vec<SourceReply>,
}

impl Data {
    fn answer(&mut self, request: &SourceRequest) -> Result<SourceData, SourceError> {
        if let Some(error) = self.failures.pop_front() {
            return Err(error);
        }
        match request {
            SourceRequest::CheckLogin if self.logged_in => Ok(SourceData::LoggedIn),
            SourceRequest::CheckLogin => Ok(SourceData::LoggedOut),
            SourceRequest::ListStores | SourceRequest::ListReviews { .. } if !self.logged_in => {
                Err(SourceError::LoginLost)
            }
            SourceRequest::ListStores => Ok(SourceData::Stores(self.stores.clone())),
            SourceRequest::ListReviews {
                platform,
                window,
                page,
                ..
            } => Ok(SourceData::Reviews(
                self.review_page(*platform, *window, *page),
            )),
        }
    }

    /// 不区分门店：预置的评价都算在请求的那家店上
    fn review_page(&self, platform: Platform, window: TimeRange, page: u32) -> ReviewPage {
        let mut matching: Vec<&Review> = self
            .reviews
            .iter()
            .filter(|review| {
                review.platform == platform
                    && (window.start_ms..=window.end_ms)
                        .contains(&review.add_time.timestamp_millis())
            })
            .collect();
        matching.sort_by_key(|review| Reverse(review.add_time));
        let total = u32::try_from(matching.len()).unwrap_or(u32::MAX);
        let skip = page.saturating_sub(1).saturating_mul(PAGE_SIZE) as usize;
        let reviews: Vec<Review> = matching
            .into_iter()
            .skip(skip)
            .take(PAGE_SIZE as usize)
            .cloned()
            .collect();
        ReviewPage { total, reviews }
    }
}

impl InMemoryReviewSource {
    fn data(&self) -> MutexGuard<'_, Data> {
        self.data
            .lock()
            .expect("持锁时只做简单的读写，不会 panic，锁不会中毒")
    }

    pub fn log_in(&self) {
        self.data().logged_in = true;
    }

    pub fn log_out(&self) {
        self.data().logged_in = false;
    }

    pub fn set_stores(&self, stores: Vec<StoreId>) {
        self.data().stores = stores;
    }

    pub fn add_reviews(&self, reviews: Vec<Review>) {
        self.data().reviews.extend(reviews);
    }

    /// 下一个请求（不论哪种）回这个错；多次调用先进先出
    pub fn fail_next(&self, error: SourceError) {
        self.data().failures.push_back(error);
    }

    /// 下一个回音带上这些续发的 cookie
    pub fn renew_cookies(&self, updates: Vec<CookieUpdate>) {
        self.data().cookie_updates.extend(updates);
    }

    /// 之后的请求只记下、不回音（模拟超时），直到 [`answer_again`](Self::answer_again)
    pub fn go_silent(&self) {
        self.data().silent = true;
    }

    pub fn answer_again(&self) {
        self.data().silent = false;
    }

    /// 收到过的全部请求，按先后
    #[must_use]
    pub fn submitted(&self) -> Vec<SubmittedRequest> {
        self.data().submitted.clone()
    }
}

impl ReviewSource for InMemoryReviewSource {
    fn submit(&self, id: RequestId, request: SourceRequest, credentials: &Credentials) {
        let mut data = self.data();
        data.submitted.push(SubmittedRequest {
            id,
            request: request.clone(),
            credentials: credentials.clone(),
        });
        if data.silent {
            return;
        }
        let outcome = data.answer(&request);
        let cookie_updates = mem::take(&mut data.cookie_updates);
        data.replies.push(SourceReply {
            id,
            outcome,
            cookie_updates,
        });
    }

    fn drain(&self) -> Vec<SourceReply> {
        mem::take(&mut self.data().replies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reviews::ReviewKey;
    use chrono::{Local, TimeZone};

    const NOW_MS: i64 = 1_794_400_000_000;

    fn review(platform: Platform, feedback_id: i64, add_ms: i64) -> Review {
        let key = ReviewKey {
            platform,
            feedback_id,
        };
        Review {
            key: key.to_string(),
            platform,
            feedback_id,
            add_time: Local.timestamp_millis_opt(add_ms).single().unwrap(),
            star: 1.0,
            content: String::new(),
            replied: false,
            source: String::new(),
            poi_name: String::new(),
            user_name: String::new(),
        }
    }

    fn reply(id: u64, outcome: Result<SourceData, SourceError>) -> SourceReply {
        SourceReply {
            id: RequestId(id),
            outcome,
            cookie_updates: Vec::new(),
        }
    }

    fn page_of(reply: &SourceReply) -> &ReviewPage {
        match &reply.outcome {
            Ok(SourceData::Reviews(page)) => page,
            other => panic!("不是评价页：{other:?}"),
        }
    }

    fn list(platform: Platform, window: TimeRange, page: u32) -> SourceRequest {
        SourceRequest::ListReviews {
            platform,
            store: StoreId::from("1".to_string()),
            window,
            page,
        }
    }

    #[test]
    fn answers_by_preset_data() {
        let source = InMemoryReviewSource::default();
        let credentials = Credentials::default();
        source.submit(RequestId(1), SourceRequest::CheckLogin, &credentials);
        source.submit(RequestId(2), SourceRequest::ListStores, &credentials);
        let window = TimeRange::ALL;
        source.submit(
            RequestId(3),
            list(Platform::Meituan, window, 1),
            &credentials,
        );
        source.log_in();
        source.set_stores(vec![StoreId::from("10000001".to_string())]);
        source.submit(RequestId(4), SourceRequest::CheckLogin, &credentials);
        source.submit(RequestId(5), SourceRequest::ListStores, &credentials);
        assert_eq!(
            source.drain(),
            vec![
                reply(1, Ok(SourceData::LoggedOut)),
                reply(2, Err(SourceError::LoginLost)),
                reply(3, Err(SourceError::LoginLost)),
                reply(4, Ok(SourceData::LoggedIn)),
                reply(
                    5,
                    Ok(SourceData::Stores(vec![StoreId::from(
                        "10000001".to_string()
                    )]))
                ),
            ]
        );
        assert!(source.drain().is_empty(), "取过就清掉");
    }

    #[test]
    fn pages_reviews_by_window() {
        let source = InMemoryReviewSource::default();
        source.log_in();
        let window = TimeRange {
            start_ms: NOW_MS - 48 * 3_600_000,
            end_ms: NOW_MS,
        };
        let inside: Vec<Review> = (1..=45)
            .map(|i| review(Platform::Meituan, i, NOW_MS - i * 60_000))
            .collect();
        source.add_reviews(inside);
        source.add_reviews(vec![review(Platform::Meituan, 99, window.start_ms - 1)]);
        let credentials = Credentials::default();
        source.submit(
            RequestId(1),
            list(Platform::Meituan, window, 1),
            &credentials,
        );
        source.submit(
            RequestId(2),
            list(Platform::Meituan, window, 3),
            &credentials,
        );
        source.submit(
            RequestId(3),
            list(Platform::Dianping, window, 1),
            &credentials,
        );
        let replies = source.drain();
        let first = page_of(&replies[0]);
        assert_eq!(first.total, 45, "窗口外的那条不算");
        assert_eq!(first.reviews.len(), 20);
        assert_eq!(first.reviews[0].feedback_id, 1, "按时间倒序");
        let third = page_of(&replies[1]);
        assert_eq!(third.reviews.len(), 5);
        assert_eq!(third.reviews[4].feedback_id, 45);
        let dianping = page_of(&replies[2]);
        assert_eq!((dianping.total, dianping.reviews.len()), (0, 0));
    }

    #[test]
    fn fail_next_and_silence() {
        let source = InMemoryReviewSource::default();
        source.log_in();
        let credentials = Credentials::from_header("a=1", "UA");
        source.fail_next(SourceError::Network);
        source.renew_cookies(vec![CookieUpdate::Remove { name: "a".into() }]);
        source.submit(RequestId(1), SourceRequest::CheckLogin, &credentials);
        source.submit(RequestId(2), SourceRequest::CheckLogin, &credentials);
        let replies = source.drain();
        assert_eq!(replies[0].outcome, Err(SourceError::Network));
        assert_eq!(
            replies[0].cookie_updates,
            [CookieUpdate::Remove { name: "a".into() }],
            "续发的 cookie 挂在下一个回音上"
        );
        assert_eq!(
            replies[1],
            reply(2, Ok(SourceData::LoggedIn)),
            "注入的错只用一次"
        );

        source.go_silent();
        source.submit(RequestId(3), SourceRequest::ListStores, &credentials);
        assert!(source.drain().is_empty(), "静默时不回音");
        let submitted = source.submitted();
        assert_eq!(submitted.len(), 3, "但请求照样记下");
        assert_eq!(submitted[2].request, SourceRequest::ListStores);
        assert_eq!(submitted[2].credentials, credentials);
        source.answer_again();
        source.submit(RequestId(4), SourceRequest::ListStores, &credentials);
        assert_eq!(source.drain().len(), 1);
    }
}
