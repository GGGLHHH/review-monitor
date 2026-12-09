//! 经营宝网站的固定地址和请求头。
//!
//! 依据（docs/接口调研.md「直连」）：2026-11-13 实测 whoami / 美团 / 点评列表只带 cookie、
//! 不带页面 H5guard 生成的 `mtgsig` 签名，都返回 200 和正常数据。所以登录以后不再需要网页。

pub const BASE: &str = "https://ecom.meituan.com";
/// 经营宝的评价管理页（不带外壳框架，手机浏览器里也能直接打开）。微信公众号提醒点开就到这里：
/// 经营宝没有单条评价的地址，只能到列表
pub const REVIEWS_PAGE: &str = "https://ecom.meituan.com/emis/evaluation/poi";
/// 网页里评价模块所在的地址；直连请求的 Referer 用它，和页面里发出的请求一致
pub const REFERER: &str = REVIEWS_PAGE;
/// 还没从登录网页拿到真实 UA 时的兜底值
pub const FALLBACK_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
/// 经营宝评价页：登录网页的起始地址（没登录会自动跳到登录页，登录完跳回这里）
pub const START_URL: &str =
    "https://ecom.meituan.com/meishi/?cate=6103#https://ecom.meituan.com/emis/evaluation/poi";
