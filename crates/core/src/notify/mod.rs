//! 推送：提醒内容、渠道端口、发件箱分发、企业微信的消息模板与机器人地址、
//! 微信公众号的模板消息、appsecret、关注者和接收人列表。
//!
//! 新增渠道 = 在 rm-adapters 里新写一个 `impl Notifier`，在组合根的渠道工厂（app 的
//! `channels::build_channels`）里登记；渠道名要写进 `notify.enabled` 的，再登记到
//! [`KNOWN_NOTIFIERS`](crate::config::KNOWN_NOTIFIERS)。
mod after_failure;
mod alert;
mod dispatcher;
mod message_template;
mod notifier;
mod webhook_url;
mod wechat_mp_follower;
mod wechat_mp_message;
mod wechat_mp_roster;
mod wechat_mp_secret;
mod wechat_mp_template;

pub use after_failure::{AfterFailure, MAX_ATTEMPTS};
pub use alert::{Alert, AlertKind, UnknownAlertKind};
pub use dispatcher::{
    ChannelHealth, Delivery, DeliveryResults, DeliveryRunner, Dispatcher, FlushReport, InlineRunner,
};
pub use message_template::{
    DEFAULT_TEMPLATE, InvalidTemplate, MessageTemplate, PLACEHOLDERS, TEMPLATE_MAX_BYTES,
    WECOM_TEXT_MAX_BYTES,
};
pub use notifier::{Notifier, NotifyError};
pub use webhook_url::{InvalidWebhookUrl, WEBHOOK_PREFIX, WebhookUrl};
pub use wechat_mp_follower::WeChatMpFollower;
pub use wechat_mp_message::{WECHAT_MP_CONTENT_MAX_CHARS, WECHAT_MP_TEMPLATE, WeChatMpMessage};
pub use wechat_mp_roster::{RosterEntry, WeChatMpRoster};
pub use wechat_mp_secret::{InvalidWeChatMpSecret, WeChatMpSecret};
pub use wechat_mp_template::WeChatMpTemplate;
