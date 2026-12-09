//! review-monitor 核心库：领域类型、端口、用例，只用纯 Rust。碰外部系统的实现在 rm-adapters。
pub mod activation;
pub mod browsing;
pub mod config;
pub mod config_store;
pub mod diagnostics;
pub mod monitoring;
pub mod notify;
pub mod reviews;

pub use reviews::{Platform, Review, ReviewKey};
