//! 什么时候把网页（WebView2）里的登录 cookie 交给 Poller。
//!
//! 接口请求由 rm-core 直接发，带的是 Poller 自己保存的那份 cookie（接口续发时会更新）。
//! 网页里的那份可能更旧，所以不能一直覆盖，只在「真的登录过」时交：
//! - 需要登录（或还没有 cookie）：网页里有新的会话就交；刚进到经营宝后台页时，同一个会话也再试一次
//! - 已登录：网页里的会话中途变了（用户在后台页里重新登录、换账号）才交
use rm_core::cred::Credentials;
use rm_core::poller::Login;

/// 这次为什么来看网页里的 cookie
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 网页刚进到经营宝后台（不是登录页）
    EnteredBackend,
    /// 需要登录期间定时看一眼
    Timer,
}

#[derive(Default)]
pub struct Harvest {
    /// 上次看到的网页会话
    seen: Option<String>,
    /// 上次交出去的会话：失效了也不反复交
    handed: Option<String>,
}

impl Harvest {
    /// web：网页里现在的 cookie 和 UA；cur：Poller 手上的；login：Poller 现在的登录状态
    pub fn should_hand(
        &mut self,
        web: &Credentials,
        cur: &Credentials,
        login: Login,
        trigger: Trigger,
    ) -> bool {
        let (out, nav) = (login == Login::Out, trigger == Trigger::EnteredBackend);
        let s = web.session();
        let prev = self.seen.replace(s.to_string());
        if s.is_empty() {
            return false;
        }
        let hand = if out || cur.session().is_empty() {
            nav || (s != cur.session() && self.handed.as_deref() != Some(s))
        } else if s == cur.session() {
            !web.user_agent.is_empty() && web.user_agent != cur.user_agent
        } else {
            prev.is_some_and(|p| p != s)
        };
        if hand {
            self.handed = Some(s.to_string());
        }
        hand
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::cred::SESSION_COOKIE;

    fn cred(session: &str, ua: &str) -> Credentials {
        let h = if session.is_empty() {
            "_lxsdk=1".to_string()
        } else {
            format!("{SESSION_COOKIE}={session}; _lxsdk=1")
        };
        Credentials::from_header(&h, ua)
    }
    fn none() -> Credentials {
        Credentials::default()
    }

    #[test]
    fn upgrade_takes_existing_login() {
        // 旧版只把登录状态存在网页里：新版第一次启动直接沿用，不用重新登录
        assert!(Harvest::default().should_hand(&cred("a", ""), &none(), Login::In, Trigger::Timer));
    }

    #[test]
    fn no_session_is_never_handed() {
        let mut h = Harvest::default();
        assert!(
            !h.should_hand(
                &cred("", "UA"),
                &none(),
                Login::Out,
                Trigger::EnteredBackend
            ),
            "只有埋点 cookie，没登录"
        );
    }

    #[test]
    fn login_after_lost_is_handed_once() {
        let mut h = Harvest::default();
        assert!(
            !h.should_hand(
                &cred("old", "UA"),
                &cred("old", "UA"),
                Login::Out,
                Trigger::Timer
            ),
            "还是失效的那个会话"
        );
        assert!(h.should_hand(
            &cred("new", "UA"),
            &cred("old", "UA"),
            Login::Out,
            Trigger::Timer
        ));
        // 接口把 Poller 手上的会话删了，也不拿同一个会话反复试
        assert!(!h.should_hand(
            &cred("new", "UA"),
            &cred("", "UA"),
            Login::Out,
            Trigger::Timer
        ));
        assert!(
            h.should_hand(
                &cred("new", "UA"),
                &cred("", "UA"),
                Login::Out,
                Trigger::EnteredBackend
            ),
            "又进了后台页，再试一次"
        );
    }

    #[test]
    fn stale_web_cookie_does_not_replace_working_one() {
        // 程序启动：Poller 的会话被接口续发过，网页里的是旧的
        let mut h = Harvest::default();
        assert!(!h.should_hand(
            &cred("old", "UA"),
            &cred("renewed", "UA"),
            Login::In,
            Trigger::Timer
        ));
        assert!(!h.should_hand(
            &cred("old", "UA"),
            &cred("renewed", "UA"),
            Login::In,
            Trigger::EnteredBackend
        ));
    }

    #[test]
    fn switching_account_while_logged_in_is_handed() {
        let mut h = Harvest::default();
        assert!(!h.should_hand(
            &cred("a", "UA"),
            &cred("a", "UA"),
            Login::In,
            Trigger::EnteredBackend
        ));
        assert!(
            !h.should_hand(
                &cred("", "UA"),
                &cred("a", "UA"),
                Login::In,
                Trigger::EnteredBackend
            ),
            "在网页里退出了"
        );
        assert!(
            h.should_hand(
                &cred("b", "UA"),
                &cred("a", "UA"),
                Login::In,
                Trigger::EnteredBackend
            ),
            "又登录了另一个账号"
        );
        assert!(!h.should_hand(
            &cred("b", "UA"),
            &cred("b", "UA"),
            Login::In,
            Trigger::EnteredBackend
        ));
    }

    #[test]
    fn fills_in_real_user_agent() {
        // 启动时还不知道网页的 UA，页面载入后补上；之后一样就不再交
        let mut h = Harvest::default();
        assert!(h.should_hand(&cred("a", ""), &none(), Login::In, Trigger::Timer));
        assert!(h.should_hand(
            &cred("a", "UA"),
            &cred("a", ""),
            Login::In,
            Trigger::EnteredBackend
        ));
        assert!(!h.should_hand(
            &cred("a", "UA"),
            &cred("a", "UA"),
            Login::In,
            Trigger::EnteredBackend
        ));
    }
}
