//! Windows 系统通知（WinRT Toast）。
//!
//! 点通知会打开 `review-monitor://` 链接（protocol 激活）：程序退出后从操作中心点也有效。
//! 链接的注册、转发在 app 里做（`crates/app/src/activation.rs`）。
use rm_core::activation::Activation;
use rm_core::notify::{Alert, Notifier, NotifyError};
use std::sync::OnceLock;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{
    NotificationSetting, ToastNotification, ToastNotificationManager,
};
use windows::core::{Error, HSTRING};

/// 没注册自己的应用 ID 时借用 PowerShell 的，通知照样能弹，只是标题栏显示「Windows PowerShell」
pub const POWERSHELL_APP_ID: &str =
    r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

static APP_ID: OnceLock<String> = OnceLock::new();

/// 启动时调用一次：设置通知用的应用 ID（之后新建的 WindowsToastNotifier 都用它）
pub fn set_app_id(id: &str) {
    let _ = APP_ID.set(id.to_string());
}

/// 系统认不认这个应用 ID（注册表里登记过、用户没关掉它的通知）
#[must_use]
pub fn app_id_enabled(id: &str) -> bool {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))
        .and_then(|notifier| notifier.Setting())
        .is_ok_and(|setting| setting == NotificationSetting::Enabled)
}

/// Windows 系统通知渠道，id 是 `"toast"`
pub struct WindowsToastNotifier {
    app_id: String,
}

impl Default for WindowsToastNotifier {
    fn default() -> Self {
        Self {
            app_id: APP_ID
                .get()
                .cloned()
                .unwrap_or_else(|| POWERSHELL_APP_ID.to_string()),
        }
    }
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// 通知内容（ToastGeneric 模板）
#[must_use]
pub fn toast_xml(alert: &Alert) -> String {
    let launch = Activation::from(alert).uri();
    format!(
        r#"<toast launch="{}" activationType="protocol" duration="long"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape_xml(&launch),
        escape_xml(&alert.title),
        escape_xml(&alert.body)
    )
}

impl WindowsToastNotifier {
    fn show(&self, alert: &Alert) -> Result<(), Error> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(toast_xml(alert)))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&self.app_id))?
            .Show(&toast)
    }
}

impl Notifier for WindowsToastNotifier {
    fn id(&self) -> &'static str {
        "toast"
    }

    fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
        // 本机系统接口出错不是「连不上」：照常记失败次数，5 次后放弃（发件箱不会每轮都卡在它上面）
        self.show(alert).map_err(|e| NotifyError::Rejected {
            reason: format!("系统通知出错：{e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::notify::AlertKind;

    #[test]
    fn powershell_id_is_enabled() {
        assert!(POWERSHELL_APP_ID.ends_with(r"\WindowsPowerShell\v1.0\powershell.exe"));
        assert!(app_id_enabled(POWERSHELL_APP_ID));
        assert!(!app_id_enabled("ReviewMonitor.NoSuchApp.Test"));
    }

    #[test]
    fn xml_escapes_and_links() {
        let mut alert = Alert::system(
            AlertKind::NewBadReview,
            "点评 2.5★ 新差评",
            "11-10 19:49  菜<咸>了 & \"贵\"",
        );
        alert.review_key = Some("dp:3550718756".into());
        let xml = toast_xml(&alert);
        assert!(
            xml.contains(r#"launch="review-monitor://open?review=dp:3550718756""#),
            "{xml}"
        );
        assert!(xml.contains("菜&lt;咸&gt;了 &amp; &quot;贵&quot;"), "{xml}");
        // 能被系统的 XML 解析器读进去
        XmlDocument::new()
            .unwrap()
            .LoadXml(&HSTRING::from(xml))
            .unwrap();
    }
}
