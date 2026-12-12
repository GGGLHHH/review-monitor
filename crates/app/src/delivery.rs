//! 推送放在后台线程上发：微信、企业微信每条都要联网，一批可能要好几秒，放在界面线程上会卡住窗口。
use rm_core::notify::{Delivery, DeliveryResults, DeliveryRunner};
use std::sync::mpsc::{self, Receiver, SendError, Sender, TryRecvError};
use std::thread;

/// 常驻的推送线程：Poller 交来一批，它发完把结果送回来，主循环下一拍取走记进发件箱。
/// 推送线程起不来或者中途没了，就退回到界面线程上发，不能从此不发
pub struct BackgroundRunner {
    /// 推送线程没了就是 None
    jobs: Option<Sender<Delivery>>,
    results: Receiver<DeliveryResults>,
    /// 就地发完的结果
    inline: Option<DeliveryResults>,
}

impl BackgroundRunner {
    #[must_use]
    pub fn spawn() -> Self {
        let (job_sender, jobs) = mpsc::channel::<Delivery>();
        let (result_sender, results) = mpsc::channel();
        let spawned = thread::Builder::new().name("push".into()).spawn(move || {
            for delivery in jobs {
                if result_sender.send(delivery.run()).is_err() {
                    return;
                }
            }
        });
        if let Err(e) = &spawned {
            tracing::error!("推送线程没起来，改在界面线程上发: {e}");
        }
        Self {
            jobs: spawned.is_ok().then_some(job_sender),
            results,
            inline: None,
        }
    }
}

impl DeliveryRunner for BackgroundRunner {
    fn submit(&mut self, delivery: Delivery) {
        let Some(jobs) = &self.jobs else {
            self.inline = Some(delivery.run());
            return;
        };
        if let Err(SendError(delivery)) = jobs.send(delivery) {
            tracing::error!("推送线程没了，改在界面线程上发");
            self.jobs = None;
            self.inline = Some(delivery.run());
        }
    }

    fn collect(&mut self) -> Option<DeliveryResults> {
        if let Some(done) = self.inline.take() {
            return Some(done);
        }
        match self.results.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                // 推送线程发到一半 panic 了：这批结果拿不回来，当作都没发（发件箱里还是待发，下一轮再发）
                tracing::error!("推送线程意外退出，之后改在界面线程上发");
                self.jobs = None;
                Some(DeliveryResults::default())
            }
        }
    }
}
