//! 配置文件 config.toml：默认值、校验、损坏回退、原子保存。
use crate::platform::Platform;
use crate::rules::Rules;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub poll: PollConfig,
    pub rules: RulesConfig,
    pub notify: NotifyConfig,
}

/// config.toml 的 `[poll]` 段
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PollConfig {
    pub interval_minutes: u32,
    pub jitter_percent: u32,
    pub overlap_minutes: u32,
    pub first_run_lookback_hours: u32,
    pub max_pages: u32,
}

/// config.toml 的 `[rules]` 段
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RulesConfig {
    pub meituan_max_star: f32,
    pub dianping_max_star: f32,
    pub platforms: Vec<Platform>,
    pub only_unreplied: bool,
    pub alert_existing_on_first_run: bool,
}

/// config.toml 的 `[notify]` 段
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    /// 启用的推送渠道 id，例如 ["toast"]
    pub enabled: Vec<String>,
}

/// [`Config::load_or_default`] 的结果：用上的配置，以及要给用户看的警告（文件损坏回退了默认值时才有）
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    pub warning: Option<String>,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            interval_minutes: 3,
            jitter_percent: 20,
            overlap_minutes: 120,
            first_run_lookback_hours: 48,
            max_pages: 5,
        }
    }
}
impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            meituan_max_star: 3.5,
            dianping_max_star: 3.5,
            platforms: Platform::ALL.to_vec(),
            only_unreplied: false,
            alert_existing_on_first_run: false,
        }
    }
}
impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: vec!["toast".into()],
        }
    }
}

/// 已知的推送渠道 id（新增渠道时在这里登记）
pub const KNOWN_NOTIFIERS: &[&str] = &["toast"];

impl Config {
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let poll = &self.poll;
        if !(1..=120).contains(&poll.interval_minutes) {
            errors.push("轮询间隔必须在 1–120 分钟之间".into());
        }
        if poll.jitter_percent > 50 {
            errors.push("随机抖动必须在 0–50% 之间".into());
        }
        if poll.overlap_minutes > 24 * 60 {
            errors.push("重叠回看不能超过 1440 分钟".into());
        }
        if !(1..=24 * 30).contains(&poll.first_run_lookback_hours) {
            errors.push("首次回看必须在 1–720 小时之间".into());
        }
        if !(1..=50).contains(&poll.max_pages) {
            errors.push("最大翻页数必须在 1–50 之间".into());
        }
        let rules = &self.rules;
        let mut check_star = |platform: Platform, max_star: f32| {
            if !(0.5..=5.0).contains(&max_star) {
                errors.push(format!("{}差评阈值必须在 0.5–5 星之间", platform.label()));
            }
        };
        check_star(Platform::Meituan, rules.meituan_max_star);
        check_star(Platform::Dianping, rules.dianping_max_star);
        if rules.platforms.is_empty() {
            errors.push("至少要监控一个平台".into());
        }
        for notifier in &self.notify.enabled {
            if !KNOWN_NOTIFIERS.contains(&notifier.as_str()) {
                errors.push(format!("未知的推送渠道：{notifier}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    #[must_use]
    pub fn rules(&self) -> Rules {
        Rules {
            meituan_max_star: self.rules.meituan_max_star,
            dianping_max_star: self.rules.dianping_max_star,
            platforms: self.rules.platforms.clone(),
            only_unreplied: self.rules.only_unreplied,
        }
    }

    /// 读配置；文件不存在 → 默认值；损坏或不合法 → 默认值 + 警告，并把原文件备份为 `.bad`
    #[must_use]
    pub fn load_or_default(path: &Path) -> LoadedConfig {
        let Ok(text) = fs::read_to_string(path) else {
            return LoadedConfig {
                config: Config::default(),
                warning: None,
            };
        };
        let parsed: Result<Config, _> = toml::from_str(&text);
        let checked =
            parsed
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

    /// 校验后原子写入（先写临时文件再改名）
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()
            .map_err(|errors| anyhow::anyhow!(errors.join("；")))?;
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let temporary = path.with_extension("toml.tmp");
        fs::write(&temporary, toml::to_string_pretty(self)?)?;
        fs::rename(&temporary, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let config = Config::default();
        assert_eq!(
            (
                config.poll.interval_minutes,
                config.poll.jitter_percent,
                config.poll.overlap_minutes
            ),
            (3, 20, 120)
        );
        assert_eq!(
            (config.poll.first_run_lookback_hours, config.poll.max_pages),
            (48, 5)
        );
        assert_eq!(
            (
                config.rules.meituan_max_star,
                config.rules.dianping_max_star
            ),
            (3.5, 3.5)
        );
        assert_eq!(
            config.rules.platforms,
            vec![Platform::Meituan, Platform::Dianping]
        );
        assert!(!config.rules.only_unreplied && !config.rules.alert_existing_on_first_run);
        assert_eq!(config.notify.enabled, vec!["toast".to_string()]);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn validate_rejects() {
        let mut config = Config::default();
        config.poll.interval_minutes = 0;
        config.poll.jitter_percent = 60;
        config.rules.dianping_max_star = 6.0;
        let errors = config.validate().unwrap_err();
        assert_eq!(errors.len(), 3);
        assert!(errors.iter().any(|m| m.contains("轮询间隔")));
        assert!(errors.iter().any(|m| m.contains("点评差评阈值")));
    }

    #[test]
    fn corrupt_file_falls_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "this is = = not toml").unwrap();
        let loaded = Config::load_or_default(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.unwrap().contains("默认配置"));
        assert!(directory.path().join("config.toml.bad").exists());
    }

    #[test]
    fn invalid_values_in_file_fall_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[poll]\ninterval_minutes = 999\n").unwrap();
        let loaded = Config::load_or_default(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.unwrap().contains("轮询间隔"));
    }

    #[test]
    fn partial_file_uses_defaults_for_rest() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[poll]\ninterval_minutes = 5\n").unwrap();
        let loaded = Config::load_or_default(&path);
        assert!(loaded.warning.is_none());
        assert_eq!(loaded.config.poll.interval_minutes, 5);
        assert_eq!(loaded.config.poll.jitter_percent, 20);
    }

    #[test]
    fn save_roundtrip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sub").join("config.toml");
        let mut config = Config::default();
        config.rules.meituan_max_star = 2.0;
        config.rules.platforms = vec![Platform::Dianping];
        config.save(&path).unwrap();
        assert_eq!(
            Config::load_or_default(&path),
            LoadedConfig {
                config: config.clone(),
                warning: None
            }
        );
        config.poll.interval_minutes = 0;
        assert!(config.save(&path).is_err(), "非法配置不写盘");
        assert_eq!(
            Config::load_or_default(&path).config.poll.interval_minutes,
            3
        );
    }
}
