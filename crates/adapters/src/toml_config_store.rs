//! 配置端口的 config.toml 实现：损坏回退默认值、`.bad` 备份、原子保存。
//!
//! 文件里的段名、字段名、取值写法都和旧版（rm-core 里 derive serde 的 `Config`）一样：
//! 新旧版本可以互相读对方保存的文件。默认值只在核心的 `Config::default()` 写一份。
//! 例外是微信公众号的接收人：旧写法 `open_ids` 只读不写，读到时迁移成 `[[notify.wechat_mp.recipients]]`；
//! 只认 `open_ids` 的版本读新文件时，开着微信公众号提醒就会因为「没有接收人」把整份配置判坏。
use rm_core::Platform;
use rm_core::config::{
    Config, LoadedConfig, NotifyConfig, PollConfig, RulesConfig, WeChatMpConfig, WeChatMpRecipient,
    WeComConfig,
};
use rm_core::config_store::{ConfigError, ConfigStore};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

/// 配置存在一个 toml 文件里。克隆出的句柄指向同一个文件
#[derive(Debug, Clone)]
pub struct TomlConfigStore {
    path: PathBuf,
}

impl TomlConfigStore {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

/// 整个文件。缺的段、缺的字段用默认值
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct ConfigFile {
    poll: PollSection,
    rules: RulesSection,
    notify: NotifySection,
}

/// `[poll]` 段
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct PollSection {
    interval_minutes: u32,
    jitter_percent: u32,
    overlap_minutes: u32,
    first_run_lookback_hours: u32,
    max_pages: u32,
}

/// `[rules]` 段
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct RulesSection {
    meituan_max_star: f32,
    dianping_max_star: f32,
    platforms: Vec<PlatformName>,
    only_unreplied: bool,
    alert_existing_on_first_run: bool,
}

/// `[notify]` 段
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct NotifySection {
    enabled: Vec<String>,
    /// 旧版文件没有这一段：读成默认值（关）；旧版读新版文件时不认识这一段，忽略
    wecom: WeComSection,
    /// 同上：旧版文件没有这一段就是关
    wechat_mp: WeChatMpSection,
}

/// `[notify.wecom]` 段。机器人地址不在这里（经密钥保管加密存）
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct WeComSection {
    enabled: bool,
    mention_mobiles: Vec<String>,
    template: String,
}

/// `[notify.wechat_mp]` 段。appsecret 不在这里（经密钥保管加密存）
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct WeChatMpSection {
    enabled: bool,
    app_id: String,
    template_id: String,
    /// 旧写法：接收人只有 openid。只读不写；没有 `recipients` 时迁移成收提醒、没起名字的接收人
    #[serde(skip_serializing)]
    open_ids: Vec<String>,
    /// 写在最后：toml 的表数组（`[[notify.wechat_mp.recipients]]`）要排在普通字段后面
    recipients: Vec<RecipientSection>,
}

/// `[[notify.wechat_mp.recipients]]`：一个接收人。名字、开关没写就是空名字、不收提醒
#[derive(Serialize, Deserialize)]
struct RecipientSection {
    open_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    enabled: bool,
}

/// 文件里平台的写法：`"meituan"`、`"dianping"`
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PlatformName {
    Meituan,
    Dianping,
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self::from(&Config::default())
    }
}
impl Default for PollSection {
    fn default() -> Self {
        Self::from(&PollConfig::default())
    }
}
impl Default for RulesSection {
    fn default() -> Self {
        Self::from(&RulesConfig::default())
    }
}
impl Default for NotifySection {
    fn default() -> Self {
        Self::from(&NotifyConfig::default())
    }
}
impl Default for WeComSection {
    fn default() -> Self {
        Self::from(&WeComConfig::default())
    }
}
impl Default for WeChatMpSection {
    fn default() -> Self {
        Self::from(&WeChatMpConfig::default())
    }
}

impl From<&Config> for ConfigFile {
    fn from(config: &Config) -> Self {
        Self {
            poll: PollSection::from(&config.poll),
            rules: RulesSection::from(&config.rules),
            notify: NotifySection::from(&config.notify),
        }
    }
}
impl From<ConfigFile> for Config {
    fn from(file: ConfigFile) -> Self {
        Self {
            poll: file.poll.into(),
            rules: file.rules.into(),
            notify: file.notify.into(),
        }
    }
}

impl From<&PollConfig> for PollSection {
    fn from(poll: &PollConfig) -> Self {
        Self {
            interval_minutes: poll.interval_minutes,
            jitter_percent: poll.jitter_percent,
            overlap_minutes: poll.overlap_minutes,
            first_run_lookback_hours: poll.first_run_lookback_hours,
            max_pages: poll.max_pages,
        }
    }
}
impl From<PollSection> for PollConfig {
    fn from(poll: PollSection) -> Self {
        Self {
            interval_minutes: poll.interval_minutes,
            jitter_percent: poll.jitter_percent,
            overlap_minutes: poll.overlap_minutes,
            first_run_lookback_hours: poll.first_run_lookback_hours,
            max_pages: poll.max_pages,
        }
    }
}

impl From<&RulesConfig> for RulesSection {
    fn from(rules: &RulesConfig) -> Self {
        Self {
            meituan_max_star: rules.meituan_max_star,
            dianping_max_star: rules.dianping_max_star,
            platforms: rules
                .platforms
                .iter()
                .copied()
                .map(PlatformName::from)
                .collect(),
            only_unreplied: rules.only_unreplied,
            alert_existing_on_first_run: rules.alert_existing_on_first_run,
        }
    }
}
impl From<RulesSection> for RulesConfig {
    fn from(rules: RulesSection) -> Self {
        Self {
            meituan_max_star: rules.meituan_max_star,
            dianping_max_star: rules.dianping_max_star,
            platforms: rules.platforms.into_iter().map(Platform::from).collect(),
            only_unreplied: rules.only_unreplied,
            alert_existing_on_first_run: rules.alert_existing_on_first_run,
        }
    }
}

impl From<&NotifyConfig> for NotifySection {
    fn from(notify: &NotifyConfig) -> Self {
        Self {
            enabled: notify.enabled.clone(),
            wecom: WeComSection::from(&notify.wecom),
            wechat_mp: WeChatMpSection::from(&notify.wechat_mp),
        }
    }
}
impl From<NotifySection> for NotifyConfig {
    fn from(notify: NotifySection) -> Self {
        Self {
            enabled: notify.enabled,
            wecom: notify.wecom.into(),
            wechat_mp: notify.wechat_mp.into(),
        }
    }
}

impl From<&WeComConfig> for WeComSection {
    fn from(wecom: &WeComConfig) -> Self {
        Self {
            enabled: wecom.enabled,
            mention_mobiles: wecom.mention_mobiles.clone(),
            template: wecom.template.clone(),
        }
    }
}
impl From<WeComSection> for WeComConfig {
    fn from(wecom: WeComSection) -> Self {
        Self {
            enabled: wecom.enabled,
            mention_mobiles: wecom.mention_mobiles,
            template: wecom.template,
        }
    }
}

impl From<&WeChatMpConfig> for WeChatMpSection {
    fn from(wechat_mp: &WeChatMpConfig) -> Self {
        Self {
            enabled: wechat_mp.enabled,
            app_id: wechat_mp.app_id.clone(),
            template_id: wechat_mp.template_id.clone(),
            open_ids: Vec::new(),
            recipients: wechat_mp
                .recipients
                .iter()
                .map(RecipientSection::from)
                .collect(),
        }
    }
}
impl From<WeChatMpSection> for WeChatMpConfig {
    fn from(wechat_mp: WeChatMpSection) -> Self {
        let recipients = if wechat_mp.recipients.is_empty() {
            recipients_from_open_ids(wechat_mp.open_ids)
        } else {
            wechat_mp
                .recipients
                .into_iter()
                .map(WeChatMpRecipient::from)
                .collect()
        };
        Self {
            enabled: wechat_mp.enabled,
            app_id: wechat_mp.app_id,
            template_id: wechat_mp.template_id,
            recipients,
        }
    }
}

/// 旧写法 `open_ids` 迁移成接收人：旧配置里的人本来就在收提醒，所以都开着、名字空。
/// 旧版允许填重（发送时只发一次），新版判重复为错：这里只留第一个，免得整份配置被判坏
fn recipients_from_open_ids(open_ids: Vec<String>) -> Vec<WeChatMpRecipient> {
    let mut seen: HashSet<String> = HashSet::new();
    open_ids
        .into_iter()
        .filter(|open_id| seen.insert(open_id.clone()))
        .map(|open_id| WeChatMpRecipient {
            open_id,
            name: String::new(),
            enabled: true,
        })
        .collect()
}

impl From<&WeChatMpRecipient> for RecipientSection {
    fn from(recipient: &WeChatMpRecipient) -> Self {
        Self {
            open_id: recipient.open_id.clone(),
            name: recipient.name.clone(),
            enabled: recipient.enabled,
        }
    }
}
impl From<RecipientSection> for WeChatMpRecipient {
    fn from(recipient: RecipientSection) -> Self {
        Self {
            open_id: recipient.open_id,
            name: recipient.name,
            enabled: recipient.enabled,
        }
    }
}

impl From<Platform> for PlatformName {
    fn from(platform: Platform) -> Self {
        match platform {
            Platform::Meituan => PlatformName::Meituan,
            Platform::Dianping => PlatformName::Dianping,
        }
    }
}
impl From<PlatformName> for Platform {
    fn from(name: PlatformName) -> Self {
        match name {
            PlatformName::Meituan => Platform::Meituan,
            PlatformName::Dianping => Platform::Dianping,
        }
    }
}

fn storage(error: impl Into<Box<dyn Error + Send + Sync>>) -> ConfigError {
    ConfigError::Storage {
        source: error.into(),
    }
}

impl ConfigStore for TomlConfigStore {
    fn load(&self) -> LoadedConfig {
        let path = &self.path;
        let Ok(text) = fs::read_to_string(path) else {
            return LoadedConfig {
                config: Config::default(),
                warning: None,
            };
        };
        let parsed: Result<ConfigFile, _> = toml::from_str(&text);
        let checked = parsed
            .map(Config::from)
            .map_err(|e| e.to_string())
            .and_then(|config| match config.validate() {
                Ok(()) => Ok(config),
                Err(errors) => Err(errors.join("；")),
            });
        match checked {
            Ok(config) => LoadedConfig {
                config,
                warning: None,
            },
            Err(why) => {
                let backup = path.with_extension("toml.bad");
                let _ = fs::copy(path, &backup);
                LoadedConfig {
                    config: Config::default(),
                    warning: Some(format!(
                        "配置文件有误，已改用默认配置（原文件备份为 {}）：{why}",
                        backup.display()
                    )),
                }
            }
        }
    }

    fn save(&self, config: &Config) -> Result<(), ConfigError> {
        config
            .validate()
            .map_err(|problems| ConfigError::Invalid { problems })?;
        let path = &self.path;
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(storage)?;
        }
        let text = toml::to_string_pretty(&ConfigFile::from(config)).map_err(storage)?;
        let temporary = path.with_extension("toml.tmp");
        fs::write(&temporary, text).map_err(storage)?;
        fs::rename(&temporary, path).map_err(storage)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rm_core::config::{WeChatMpConfig, WeChatMpRecipient, WeComConfig};

    #[test]
    fn corrupt_file_falls_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "this is = = not toml").unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.unwrap().contains("默认配置"));
        assert!(directory.path().join("config.toml.bad").exists());
    }

    #[test]
    fn invalid_values_in_file_fall_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[poll]\ninterval_minutes = 999\n").unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.unwrap().contains("轮询间隔"));
    }

    #[test]
    fn partial_file_uses_defaults_for_rest() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[poll]\ninterval_minutes = 5\n").unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert!(loaded.warning.is_none());
        assert_eq!(loaded.config.poll.interval_minutes, 5);
        assert_eq!(loaded.config.poll.jitter_percent, 20);
    }

    #[test]
    fn save_roundtrip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sub").join("config.toml");
        let store = TomlConfigStore::new(path);
        let mut config = Config::default();
        config.rules.meituan_max_star = 2.0;
        config.rules.platforms = vec![Platform::Dianping];
        store.save(&config).unwrap();
        assert_eq!(
            store.load(),
            LoadedConfig {
                config: config.clone(),
                warning: None
            }
        );
        config.poll.interval_minutes = 0;
        assert!(
            matches!(store.save(&config), Err(ConfigError::Invalid { .. })),
            "非法配置不写盘"
        );
        assert_eq!(store.load().config.poll.interval_minutes, 3);
    }

    /// 旧版的完整配置文件（README 里那段），没有 [notify.wecom]
    const OLD_FILE: &str = r#"[poll]
interval_minutes = 3           # 检查间隔，1–120
jitter_percent = 20            # 间隔随机浮动，0–50
overlap_minutes = 120          # 每次往前多查一段，防止漏掉延迟出现的评价，0–1440
first_run_lookback_hours = 48  # 首次运行回看多久，1–720
max_pages = 5                  # 每个平台每轮最多翻几页（每页 20 条），1–50

[rules]
meituan_max_star = 3.5         # 美团 ≤ 这个星级算差评，0.5–5
dianping_max_star = 3.5        # 点评同上
platforms = ["meituan", "dianping"]
only_unreplied = false         # 只提醒还没回复的
alert_existing_on_first_run = false

[notify]
enabled = ["toast"]
"#;

    fn wecom_on() -> Config {
        let mut config = Config::default();
        config.notify.wecom = WeComConfig {
            enabled: true,
            mention_mobiles: vec!["13800000000".into(), "所有人".into()],
            template: "第一行 {平台}\n第二行 {内容}".into(),
        };
        config
    }

    #[test]
    fn file_without_wecom_section_disables_wecom() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, OLD_FILE).unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.config.notify.wecom, WeComConfig::default());
    }

    #[test]
    fn wecom_section_roundtrips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let store = TomlConfigStore::new(path.clone());
        let config = wecom_on();
        store.save(&config).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[notify.wecom]"), "{text}");
        assert_eq!(
            store.load(),
            LoadedConfig {
                config,
                warning: None
            }
        );
    }

    #[test]
    fn wecom_is_never_listed_in_notify_enabled() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        TomlConfigStore::new(path.clone())
            .save(&wecom_on())
            .unwrap();
        let value: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["notify"]["enabled"],
            toml::Value::Array(vec![toml::Value::String("toast".into())])
        );
    }

    #[test]
    fn saved_file_has_no_webhook() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        TomlConfigStore::new(path.clone())
            .save(&wecom_on())
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("qyapi"), "{text}");
    }

    fn wechat_mp_on() -> Config {
        let mut config = Config::default();
        config.notify.wechat_mp = WeChatMpConfig {
            enabled: true,
            app_id: "wx0123456789abcdef".into(),
            template_id: "ngqIpbwh8bUfcSsECmogfXcV14J0tQlEpBO27izEYtY".into(),
            recipients: vec![
                WeChatMpRecipient {
                    open_id: ALICE.into(),
                    name: "店长".into(),
                    enabled: true,
                },
                WeChatMpRecipient {
                    open_id: BOB.into(),
                    name: String::new(),
                    enabled: false,
                },
            ],
        };
        config
    }

    const ALICE: &str = "o6_bmjrPTlm6_2sgVt7hMZOPfL2M";
    const BOB: &str = "o6_bmasdasdsad6_2sgVt7hMZOPfL";

    #[test]
    fn file_without_wechat_mp_section_disables_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, OLD_FILE).unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.config.notify.wechat_mp, WeChatMpConfig::default());
    }

    #[test]
    fn wechat_mp_section_roundtrips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let store = TomlConfigStore::new(path.clone());
        let config = wechat_mp_on();
        store.save(&config).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[notify.wechat_mp]"), "{text}");
        assert!(text.contains("app_id = \"wx0123456789abcdef\""), "{text}");
        assert!(
            text.contains("[[notify.wechat_mp.recipients]]"),
            "接收人一人一段：{text}"
        );
        assert!(text.contains("name = \"店长\""), "{text}");
        assert!(!text.contains("open_ids"), "不再写旧的 open_ids：{text}");
        assert_eq!(
            store.load(),
            LoadedConfig {
                config,
                warning: None
            }
        );
    }

    /// 旧版的 [notify.wechat_mp]：接收人只有 openid（填重了也算合法）
    const OLD_WECHAT_MP: &str = r#"
[notify.wechat_mp]
enabled = true
app_id = "wx0123456789abcdef"
template_id = "template-0001"
open_ids = ["o6_bmjrPTlm6_2sgVt7hMZOPfL2M", "o6_bmasdasdsad6_2sgVt7hMZOPfL", "o6_bmjrPTlm6_2sgVt7hMZOPfL2M"]
"#;

    #[test]
    fn old_open_ids_become_receiving_recipients() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, format!("{OLD_FILE}{OLD_WECHAT_MP}")).unwrap();
        let store = TomlConfigStore::new(path.clone());
        let loaded = store.load();
        assert_eq!(loaded.warning, None);
        let unnamed = |open_id: &str| WeChatMpRecipient {
            open_id: open_id.into(),
            name: String::new(),
            enabled: true,
        };
        let wechat_mp = &loaded.config.notify.wechat_mp;
        assert!(wechat_mp.enabled);
        assert_eq!(
            wechat_mp.recipients,
            [unnamed(ALICE), unnamed(BOB)],
            "旧配置里的人本来就在收提醒；重复的只留一个"
        );

        store.save(&loaded.config).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("open_ids"), "{text}");
        assert_eq!(store.load(), loaded, "迁移后存一遍，再读还是一样");
    }

    #[test]
    fn recipients_win_over_old_open_ids() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let text = format!(
            "{OLD_WECHAT_MP}\n[[notify.wechat_mp.recipients]]\nopen_id = \"{BOB}\"\nname = \"后厨\"\nenabled = true\n"
        );
        fs::write(&path, text).unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.warning, None);
        assert_eq!(
            loaded.config.notify.wechat_mp.recipients,
            [WeChatMpRecipient {
                open_id: BOB.into(),
                name: "后厨".into(),
                enabled: true,
            }]
        );
    }

    #[test]
    fn recipient_without_name_or_switch_does_not_receive() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let text = format!("[[notify.wechat_mp.recipients]]\nopen_id = \"{ALICE}\"\n");
        fs::write(&path, text).unwrap();
        let loaded = TomlConfigStore::new(path).load();
        assert_eq!(loaded.warning, None);
        assert_eq!(
            loaded.config.notify.wechat_mp.recipients,
            [WeChatMpRecipient {
                open_id: ALICE.into(),
                name: String::new(),
                enabled: false,
            }]
        );
    }

    #[test]
    fn wechat_mp_is_never_listed_in_notify_enabled() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        TomlConfigStore::new(path.clone())
            .save(&wechat_mp_on())
            .unwrap();
        let value: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["notify"]["enabled"],
            toml::Value::Array(vec![toml::Value::String("toast".into())])
        );
        assert_eq!(
            value["notify"]["wechat_mp"]["enabled"],
            toml::Value::Boolean(true)
        );
    }

    #[test]
    fn saved_file_has_no_wechat_mp_secret() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        TomlConfigStore::new(path.clone())
            .save(&wechat_mp_on())
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn saved_file_keeps_field_names() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        TomlConfigStore::new(path.clone())
            .save(&Config::default())
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        for expected in [
            "[poll]",
            "interval_minutes = 3",
            "[rules]",
            // 和旧版一样用 to_string_pretty：多于一项的数组一行一项
            "platforms = [\n    \"meituan\",\n    \"dianping\",\n]",
            "[notify]",
            r#"enabled = ["toast"]"#,
        ] {
            assert!(text.contains(expected), "缺 {expected}：\n{text}");
        }
    }
}
