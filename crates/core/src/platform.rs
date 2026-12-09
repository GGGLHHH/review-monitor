//! 两个评价平台：美团、大众点评。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Meituan,
    Dianping,
}

impl Platform {
    pub const ALL: [Platform; 2] = [Platform::Meituan, Platform::Dianping];

    /// 去重键前缀
    #[must_use]
    pub fn key_prefix(self) -> &'static str {
        match self {
            Platform::Meituan => "mt",
            Platform::Dianping => "dp",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Platform::Meituan => "美团",
            Platform::Dianping => "点评",
        }
    }

    /// 与 web/reveal.js 中 REVEAL_TAB 的键一致
    #[must_use]
    pub fn js_name(self) -> &'static str {
        match self {
            Platform::Meituan => "meituan",
            Platform::Dianping => "dianping",
        }
    }

    /// [`key_prefix`](Self::key_prefix) 的反向：`"dp"` → 点评，不认识的前缀返回 None
    #[must_use]
    pub fn from_prefix(prefix: &str) -> Option<Platform> {
        match prefix {
            "mt" => Some(Platform::Meituan),
            "dp" => Some(Platform::Dianping),
            _ => None,
        }
    }
}
