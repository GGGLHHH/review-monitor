//! 后台页面：wry(WebView2) 作为子窗口嵌在 Slint 主窗口的内容区，注入 web/reveal.js。
//! 只负责登录界面与定位评价。评价数据由 rm-core 直接请求接口，不经过网页；
//! 登录后从这里取 cookie（含 httpOnly 的会话凭据）交给 Poller，时机见 [`crate::harvest`]。
use rm_core::Platform;
use rm_core::http::BASE;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
#[cfg(debug_assertions)]
use std::env;
use std::path::Path;
use std::rc::Rc;
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, dpi};

pub use rm_core::poller::START_URL;
const REVEAL_JS: &str = include_str!("../../../web/reveal.js");

/// 与 ui/app.slint 里 Layout.sidebar-w / topbar-h 一致（逻辑像素）
pub const SIDEBAR_W: f64 = 208.0;
pub const TOPBAR_H: f64 = 64.0;

/// web/reveal.js 回传的消息
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct PageMsg {
    /// nav：页面载入了；reveal：定位评价的结果
    pub kind: String,
    pub error: Option<String>,
    pub href: Option<String>,
    pub ua: Option<String>,
}

impl PageMsg {
    /// 进到了经营宝后台（不是登录页）。只有这时网页里的 cookie 才可能是登录态
    pub fn is_backend_nav(&self) -> bool {
        self.kind == "nav"
            && self.href.as_deref().is_some_and(|u| {
                u.strip_prefix(BASE)
                    .is_some_and(|rest| rest.starts_with('/'))
                    && !u.contains("/bizaccount/login")
                    && !u.contains("login.html")
            })
    }

    pub fn on_reviews(&self) -> bool {
        self.href
            .as_deref()
            .is_some_and(|x| x.contains("evaluation/poi"))
    }
}

/// 在评价页里定位一条评价的脚本；页面里还没有 reveal.js 时回 no_rm
fn reveal_js(platform: Platform, feedback_id: i64) -> String {
    format!(
        "if(window.__rm&&window.__rm.reveal){{window.__rm.reveal('{}','{feedback_id}')}}\
         else{{window.ipc.postMessage(JSON.stringify({{kind:'reveal',error:'no_rm',href:location.href}}))}}",
        platform.js_name()
    )
}

pub type Inbox = Rc<RefCell<VecDeque<PageMsg>>>;

pub struct Host {
    wv: WebView,
    /// 用户是否正看着后台页（主窗口可见且在「后台页面」标签）
    pub user_visible: Rc<Cell<bool>>,
    pending_urls: Rc<RefCell<VecDeque<String>>>,
}

impl Host {
    pub fn new(window: &slint::Window, data_dir: &Path, inbox: Inbox) -> anyhow::Result<Self> {
        // WebContext 要活得比 WebView 久：整个进程只建一个
        let ctx: &'static mut WebContext =
            Box::leak(Box::new(WebContext::new(Some(data_dir.to_path_buf()))));
        let handle = window.window_handle();
        let pending_urls: Rc<RefCell<VecDeque<String>>> = Rc::default();
        let pu = pending_urls.clone();
        let mut builder = WebViewBuilder::new_with_web_context(ctx);
        // 仅调试版：设了 RM_CDP_PORT 就开远程调试端口，方便用 tools/cdp.mjs 看已登录的页面
        #[cfg(debug_assertions)]
        if let Ok(port) = env::var("RM_CDP_PORT") {
            use wry::WebViewBuilderExtWindows;
            builder = builder.with_additional_browser_args(format!(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}"
            ));
        }
        let wv = builder
            .with_url(START_URL)
            .with_initialization_script(REVEAL_JS)
            .with_devtools(cfg!(debug_assertions))
            .with_visible(false)
            .with_bounds(Self::bounds_for(window))
            .with_ipc_handler(move |req| {
                let body = req.body();
                match serde_json::from_str::<PageMsg>(body) {
                    Ok(m) => {
                        tracing::debug!("IPC <- {}", truncate(body, 300));
                        inbox.borrow_mut().push_back(m);
                    }
                    Err(e) => tracing::warn!("无法解析的 IPC 消息 ({e}): {}", truncate(body, 200)),
                }
            })
            // 后台里 target=_blank 的链接：在同一个 WebView 里打开，不弹新窗口
            .with_new_window_req_handler(move |url, _| {
                pu.borrow_mut().push_back(url);
                NewWindowResponse::Deny
            })
            .build_as_child(&handle)?;
        Ok(Self {
            wv,
            user_visible: Rc::new(Cell::new(false)),
            pending_urls,
        })
    }

    /// 经营宝的完整 cookie 头（含 httpOnly 的会话凭据）。直接读 WebView2 的 cookie 库，
    /// 与当前页面无关；一个都没有时返回 Some("")，读不到返回 None。
    pub fn cookie_header(&self) -> Option<String> {
        let cs = self
            .wv
            .cookies_for_url(&format!("{BASE}/"))
            .inspect_err(|e| tracing::warn!("读网页 cookie 失败: {e}"))
            .ok()?;
        Some(
            cs.iter()
                .map(|c| format!("{}={}", c.name(), c.value()))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    fn bounds_for(window: &slint::Window) -> Rect {
        let s = window.size();
        let k = window.scale_factor() as f64;
        let x = (SIDEBAR_W * k).round() as u32;
        let y = (TOPBAR_H * k).round() as u32;
        Rect {
            position: dpi::PhysicalPosition::new(x as i32, y as i32).into(),
            size: dpi::PhysicalSize::new(s.width.saturating_sub(x), s.height.saturating_sub(y))
                .into(),
        }
    }

    pub fn layout(&self, window: &slint::Window) {
        let _ = self.wv.set_bounds(Self::bounds_for(window));
    }

    pub fn set_shown(&self, on: bool) {
        let _ = self.wv.set_visible(on);
        if on {
            let _ = self.wv.focus();
        }
    }

    /// 处理页面里请求打开的新窗口链接
    pub fn pump(&self) {
        while let Some(u) = self.pending_urls.borrow_mut().pop_front() {
            let _ = self.wv.load_url(&u);
        }
    }

    pub fn goto(&self, url: &str) {
        let _ = self.wv.load_url(url);
    }

    /// 在评价页里定位一条评价（结果以 kind=reveal 的消息回传）
    pub fn reveal(&self, platform: Platform, feedback_id: i64) {
        let _ = self.wv.evaluate_script(&reveal_js(platform, feedback_id));
    }
}

fn truncate(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav(href: &str) -> PageMsg {
        serde_json::from_value(serde_json::json!({ "kind": "nav", "href": href, "ua": "UA" }))
            .unwrap()
    }

    #[test]
    fn backend_nav_excludes_login_and_foreign_pages() {
        assert!(nav(START_URL).is_backend_nav());
        assert!(nav(START_URL).on_reviews());
        assert!(!nav("https://ecom.meituan.com/bizaccount/login.html?continue=x").is_backend_nav());
        assert!(!nav("https://epassport.meituan.com/account/login").is_backend_nav());
        assert!(!nav("https://ecom.meituan.com.evil.example/").is_backend_nav());
        assert!(
            !PageMsg {
                kind: "reveal".into(),
                ..nav(START_URL)
            }
            .is_backend_nav()
        );
    }

    #[test]
    fn reveal_script_matches_page_side() {
        let js = reveal_js(Platform::Dianping, 42);
        assert!(js.contains("window.__rm.reveal('dianping','42')"), "{js}");
        // 平台名要和 reveal.js 里的键对得上
        for p in Platform::ALL {
            assert!(REVEAL_JS.contains(&format!("{}: '", p.js_name())));
        }
    }
}
