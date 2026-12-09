//! 测试号里建好的模板消息模板，以及挑一个程序能用的。
use super::wechat_mp_message::WeChatMpMessage;

/// 测试号「模板消息接口」里的一个模板
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeChatMpTemplate {
    pub id: String,
    pub title: String,
    /// 模板内容，里面是 `{{名字.DATA}}` 这样的字段
    pub content: String,
}

impl WeChatMpTemplate {
    /// 模板里有没有程序要填的全部字段（字段名见 [`WeChatMpMessage::fields`]；字段前后的文字随意）
    #[must_use]
    pub fn fits(&self) -> bool {
        WeChatMpMessage::FIELD_NAMES
            .iter()
            .all(|name| self.content.contains(&format!("{{{{{name}.DATA}}}}")))
    }

    /// 挑第一个字段都对得上的模板；一个都没有就是 None（要用户照抄设置页里的内容新建）
    #[must_use]
    pub fn pick(templates: &[Self]) -> Option<&Self> {
        templates.iter().find(|template| template.fits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::WECHAT_MP_TEMPLATE;

    fn template(id: &str, content: &str) -> WeChatMpTemplate {
        WeChatMpTemplate {
            id: id.into(),
            title: "测试".into(),
            content: content.into(),
        }
    }

    #[test]
    fn suggested_template_fits() {
        assert!(template("a", WECHAT_MP_TEMPLATE).fits());
    }

    #[test]
    fn labels_around_fields_do_not_matter() {
        let relabeled = "{{title.DATA}} 平台:{{platform.DATA}} 星:{{star.DATA}} 店:{{store.DATA}} {{time.DATA}} {{content.DATA}}";
        assert!(template("a", relabeled).fits());
    }

    #[test]
    fn missing_or_renamed_field_does_not_fit() {
        let missing = WECHAT_MP_TEMPLATE.replace("{{store.DATA}}", "");
        assert!(!template("a", &missing).fits());
        let renamed = WECHAT_MP_TEMPLATE.replace("{{star.DATA}}", "{{stars.DATA}}");
        assert!(!template("a", &renamed).fits());
    }

    #[test]
    fn picks_first_fitting_template() {
        let templates = [
            template("other", "{{first.DATA}}"),
            template("good", WECHAT_MP_TEMPLATE),
            template("also-good", WECHAT_MP_TEMPLATE),
        ];
        assert_eq!(
            WeChatMpTemplate::pick(&templates).map(|t| t.id.as_str()),
            Some("good")
        );
        assert_eq!(WeChatMpTemplate::pick(&templates[..1]), None);
        assert_eq!(WeChatMpTemplate::pick(&[]), None);
    }
}
