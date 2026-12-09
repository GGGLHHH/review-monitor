//! 写死在程序里的微信公众号测试号：appID、appsecret 不在设置页配置，设置页只管接收人。
//!
//! 模板不用配置：发送时从测试号建好的模板里挑字段对得上的（见 `WeChatMpNotifier`）。
use rm_core::config::WeChatMpConfig;
use rm_core::notify::{InvalidWeChatMpSecret, WeChatMpSecret};

/// 测试号的 appID
pub const APP_ID: &str = "wx601f87bec70a7486";
// appsecret 不放明文常量：用 obfstr 在编译期加密，运行时只在 secret() 里临时解出、用完清零

/// 测试号的 appsecret。编译期从不进库的 secrets/wechat-mp.secret 注入（见 build.rs），
/// 再用 obfstr 加密，明文既不在源码里、也不在二进制里
pub fn secret() -> Result<WeChatMpSecret, InvalidWeChatMpSecret> {
    obfstr::obfstr!(env!("RM_WECHAT_MP_SECRET")).parse()
}

/// 配置里的 appID 换成写死的、模板 ID 清空（旧配置文件里可能存着别的测试号和它的模板）
pub fn apply(wechat_mp: &mut WeChatMpConfig) {
    wechat_mp.app_id = APP_ID.into();
    wechat_mp.template_id = String::new();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::config::WeChatMpRecipient;

    #[test]
    fn secret_is_valid() {
        assert!(secret().is_ok());
    }

    #[test]
    fn apply_overrides_saved_account() {
        let mut wechat_mp = WeChatMpConfig {
            enabled: true,
            app_id: "wxcff4725ccb3bd174".into(),
            template_id: "old-template".into(),
            recipients: vec![WeChatMpRecipient {
                open_id: "oXQZk3CWGGFVKBzec8WbcEdRw-U4".into(),
                name: "姐夫".into(),
                enabled: true,
            }],
        };
        apply(&mut wechat_mp);
        assert_eq!(wechat_mp.app_id, APP_ID);
        assert_eq!(wechat_mp.template_id, "", "发送时再挑模板");
        assert_eq!(wechat_mp.recipients.len(), 1, "接收人不动");
        assert!(
            wechat_mp.validate().is_ok(),
            "写死的 appID 格式对、模板 ID 可以空"
        );
    }
}
