//! 门店 id。

/// 经营宝里的一家门店（接口里的 `poiId`）。和评价 id、用户 id 一样是文本，包一层免得传混
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoreId(String);

impl StoreId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for StoreId {
    fn from(id: String) -> Self {
        Self(id)
    }
}
