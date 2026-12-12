//! 差评列表头「所有 / 已读 / 未读」的筛选。

/// 只看哪些评价：按已读状态
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFilter {
    All,
    Read,
    Unread,
}

impl ReadFilter {
    /// 界面上分段选择的下标：0 所有、1 已读、2 未读（和 app.slint 里列表头 items 的顺序一致），
    /// 认不出的当「所有」
    #[must_use]
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Read,
            2 => Self::Unread,
            _ => Self::All,
        }
    }

    /// 这条评价留不留在列表里
    #[must_use]
    pub fn keeps(self, read: bool) -> bool {
        match self {
            Self::All => true,
            Self::Read => read,
            Self::Unread => !read,
        }
    }

    /// 列表说明里加在「评价」前面的字样
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Read => "已读",
            Self::Unread => "未读",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_follows_tab_order() {
        assert_eq!(ReadFilter::from_index(0), ReadFilter::All);
        assert_eq!(ReadFilter::from_index(1), ReadFilter::Read);
        assert_eq!(ReadFilter::from_index(2), ReadFilter::Unread);
        assert_eq!(ReadFilter::from_index(7), ReadFilter::All, "认不出的当所有");
    }

    #[test]
    fn keeps_by_read_state() {
        assert!(ReadFilter::All.keeps(true) && ReadFilter::All.keeps(false));
        assert!(ReadFilter::Read.keeps(true) && !ReadFilter::Read.keeps(false));
        assert!(!ReadFilter::Unread.keeps(true) && ReadFilter::Unread.keeps(false));
    }
}
