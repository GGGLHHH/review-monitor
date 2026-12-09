# 六边形架构重构 + 企业微信群提醒 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `rm-core` 改成只有领域类型、端口、用例的纯 Rust 核心，外部依赖全部搬进新的 `rm-adapters`；在这个基础上给 Windows 版加「新差评 / 掉线 / 恢复 / 接口连续失败」的企业微信群提醒。

**Architecture:** 端口按业务语义定义（评价来源 `ReviewSource`、评价页 `MerchantConsole`、评价存储 `ReviewStore`、密钥保管 `SecretStore`、配置 `ConfigStore`、通知 `Notifier`），放在用它的核心模块里；经营宝 HTTP/JSON、SQLite、toml、DPAPI、WinRT Toast、企业微信是 `crates/adapters` 里的实现。两个组合根（`crates/app/src/main.rs`、`crates/ffi/src/lib.rs` 的 `Engine`）用 `Box<dyn Port>` 接线。代码全同步，主线程定时 tick 的节奏不变。

**Tech Stack:** Rust 2024 workspace；rusqlite 0.42（bundled）、ureq 3、toml 1、serde/serde_json、windows 0.62（WinRT Toast、DPAPI）、Slint 1.18、UniFFI 0.32、thiserror 2、chrono 0.4、rand 0.9。

**Spec:** `docs/superpowers/specs/2026-12-09-hexagonal-and-wecom-design.md`（执行者两份都读；本计划只补设计留给实施者的决定）。

## Global Constraints

- 分支：在当前分支 `refactor/hexagonal-and-wecom` 上做。每个 Task 结束一个**本地**提交；**不 push、不开 PR**（推送要用户另外批准）。
- 提交信息：Conventional Commits `<type>(<scope>): <subject>`，subject 小写开头、祈使句、无句号；正文最后一行 `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`。
- 风格：rust-style（clippy/fmt 全绿、命名、文件跟主要类型走、无 `bool` 参数、无元组返回、`lib.rs`/`mod.rs` 只有声明和 `pub use`）；架构：rust-hexagonal「交付前逐条过」。
- 核心（`crates/core`）最终 `[dependencies]` 只有 `thiserror`、`chrono`、`rand`、`tracing`；源码里不出现 ureq、rusqlite、windows、windows_sys、serde、serde_json、toml、slint、wry、uniffi、tray_icon。
- 端口错误是核心自己的枚举，适配器把外部错误装进 `Box<dyn Error + Send + Sync>` 当 source（或只留中文原因，见各端口）。
- 数据兼容：`data.db` 现有三张表（reviews、outbox、state）结构不变；state 键 `last_success`、`initialized`、`pois`、`login_lost_notified`、`credentials`、`apierr:*` 名字和取值格式不变；`config.toml` 现有字段名不变；旧版存的凭据（Windows：十六进制(DPAPI(JSON))；安卓：十六进制(JSON)）照读，新版写出的格式旧版也能读。
- 重构阶段（Task 1–3）行为不变：现有测试全部保留（可迁移、改写断言写法，见「旧测试去向」表）。
- 发件箱重试：失败后 1 / 5 / 15 / 15 分钟再试，第 5 次失败放弃（`gave_up`）。系统消息同样规则，进新增的 `system_outbox` 表。
- 企业微信：地址前缀 `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=`；HTTP 超时 5 秒；请求体 `{"msgtype":"text","text":{"content":…,"mentioned_mobile_list":[…]}}`；`errcode != 0` 算失败；文本上限 2048 字节；机器人地址只经 `SecretStore` 加密存，不进 config.toml、界面和日志只露 `key=` 末 4 位；开关只写在 `[notify.wecom]`，**不加进 `notify.enabled`**；安卓不接企业微信。
- 不改界面框架（Slint）、不改安卓界面和 UniFFI 导出的接口（Kotlin 绑定应生成出同样的 API）。

## Review Focus

1. **升级后打开旧数据**：旧版写的 `data.db`（DPAPI 加密的 cookie、`pois` 缓存、`login_lost_notified` 标记、已发送的发件项）—— 期望不用重新登录、不重复提醒、不重复发「需要重新登录」。→ Task 1 `reads_legacy_state_rows`、Task 3 `reads_credentials_sealed_by_old_version` + 人工兼容检查。
2. **机器人地址泄露**：`WebhookUrl` 被 `{:?}` 打进日志、ureq 错误文本带出 URL、config.toml 里出现地址 —— 期望任何错误、日志、配置文本里都没有 key 原文。→ Task 4 `debug_shows_only_key_tail`、`errors_never_contain_key`、`saved_file_has_no_webhook`。
3. **退回旧版**：新版保存过的 config.toml 给旧版读 —— 期望旧版不判「未知渠道」整份回退默认值，即 `notify.enabled` 里永远没有 `wecom`；新版写的凭据旧版能解。→ Task 3 `saved_credentials_use_old_json_layout`、Task 4 `wecom_is_never_listed_in_notify_enabled`。
4. **超长 / 多字节评价内容**：中文 3 字节、emoji 4 字节，内容很长 —— 期望渲染结果 ≤ 2048 字节、截断落在字符边界、末尾是「…」、不 panic。→ Task 4 `render_truncates_on_char_boundary`。
5. **开了企业微信但读不到地址**（换了 Windows 用户 DPAPI 解不开、库里值损坏）—— 期望程序照常启动、只是跳过企业微信渠道并记一条警告，不崩、不把其它渠道带挂。→ Task 4 `skips_wecom_without_webhook`、`unreadable_webhook_is_none`。

## 本计划替设计补的决定（设计第 10 节留给实施者的，以及审读时发现必须定的）

- 目录名：`reviews/`（不是 `review/`）、配置放根上 `config.rs` + `config_store.rs`（不是 `config/`）——避开 clippy 的 `module_inception`。
- `SecretStore` 用强类型方法（`load_credentials` / `save_credentials`，Task 4 加 `load_wecom_webhook` / `save_wecom_webhook`），不用设计草图里的 `SecretName` + 字符串；JSON 编码在适配器里，格式与旧版逐字节一致。Windows 与安卓共用 `SqliteSecretStore`，只差 `SecretSealing::{Dpapi, Plain}`。
- `state` 键 `pois` 的 JSON 由 `ReviewStore::cached_store_ids` / `set_cached_store_ids` 在适配器里读写，核心不碰 JSON。
- `SourceError::Unexpected` 带 `UnexpectedReason { Status, Shape }`，用来保持 `apierr:http` / `apierr:shape` / `apierr:pois` 这些 state 键不变。
- `MerchantConsole` 的结果包成 `ConsoleReply { outcome, cookie_updates }`：评价页的请求也要把续发的 cookie 交回 Poller（现在的行为）。
- Poller 对外只剩 `pump(source, now, now_ms)`（drain + tick 合一）；`on_reply`、`tick` 私有。
- 内存实现（评价存储、评价来源、密钥保管）用 `Arc<Mutex<…>>`，克隆共享数据，测试里用它模拟「重启后打开同一个库」。
- 契约测试是 `rm_core::monitoring::review_store_contract` 里一组 `pub fn xxx(store: &mut dyn ReviewStore)`，经 feature `contract-tests` 给适配器的 dev-dependency 用。
- 系统消息：`Dispatcher::system` 先给每个渠道入 `system_outbox` 再立即发；入队失败才退回直接发一次。
- 企业微信：渠道 id `wecom`；默认模板、错误文案、2048 字节截断算法、模板 1024 字节上限、手机号规则、「所有人」→ `@all` 见 Task 4。

---

## 完成后的文件结构

```text
crates/core/                       rm-core：纯 Rust
  Cargo.toml                       deps: thiserror, chrono, rand, tracing；[features] contract-tests = []
  tests/architecture.rs            架构测试（rust-hexagonal 模板）
  src/
    lib.rs                         pub mod activation, browsing, config, config_store, monitoring, notify, reviews; pub use reviews::{Platform, Review, ReviewKey}
    activation.rs                  review-monitor:// 链接（内容不变）
    config.rs                      Config + 各段 + WeComConfig + LoadedConfig + KNOWN_NOTIFIERS + 校验
    config_store.rs                ConfigStore 端口 + ConfigError
    reviews/                       mod.rs, platform.rs, review.rs, review_key.rs, rules.rs, stars.rs(fmt_star, star_bucket), time_range.rs
    monitoring/                    mod.rs, poller.rs(Poller, Status, PAGE_SIZE), login.rs, schedule.rs, credentials.rs(Credentials, CookieUpdate, SESSION_COOKIE),
                                   store_id.rs, review_store.rs, in_memory_review_store.rs, review_store_contract.rs,
                                   review_source.rs, in_memory_review_source.rs, secret_store.rs, in_memory_secret_store.rs
    browsing/                      mod.rs, filter_group.rs, star_band.rs, feedback.rs, feedback_query.rs, merchant_console.rs, reply_content.rs
    notify/                        mod.rs, alert.rs, notifier.rs, dispatcher.rs, after_failure.rs, message_template.rs, webhook_url.rs
crates/adapters/                   rm-adapters
  tests/fixtures/{mt_list,dp_list}.json   （从 crates/core/tests/fixtures 搬来）
  src/
    lib.rs                         模块声明 + pub use
    meituan/                       mod.rs, site.rs, call.rs, http_request.rs, http_reply.rs, http_client.rs, parse_error.rs, text.rs,
                                   list_json.rs, feedback_json.rs, account_json.rs, request_body.rs, reply_json.rs, set_cookie.rs, meituan_client.rs
    sqlite_review_store.rs
    sqlite_secret_store.rs         SqliteSecretStore + SecretSealing
    dpapi.rs                       #[cfg(windows)]
    toml_config_store.rs
    windows_toast_notifier.rs      #[cfg(windows)]
    wecom_notifier.rs
crates/app/src/channels.rs         组合根的渠道工厂 build_dispatcher（新）
```

说明：
- 设计第 5 节写的 `review/`、`config/` 目录改为 `reviews/` 和根上的 `config.rs` + `config_store.rs`：`review/review.rs`、`config/config.rs` 会触发 clippy 默认的 `module_inception`。
- 设计里的 `dpapi_secret_store.rs` / `plain_secret_store.rs` 合成一个 `SqliteSecretStore` + `SecretSealing { Dpapi, Plain }`：两者只差加不加密，存储位置（data.db 的 state 表）、编码（十六进制）、JSON 格式完全一样。
- 各 `mod.rs` 里子模块一律私有（`mod x;`），对外只 `pub use` 需要的条目；`review_store_contract` 例外，见 Task 1。

## 标准验证（下文写「跑标准验证」即指这一组，全部在仓库根、Git Bash 里跑）

```bash
T=D:/Home/.tmp/claude/s/974148340171/scratchpad/target
cargo fmt --all -- --check
cargo +nightly fmt --all -- --check --config imports_granularity=Module,hex_literal_case=Lower,format_macro_matchers=true
cargo clippy --workspace --all-targets --all-features --target-dir $T -- -D warnings
cargo test --workspace --target-dir $T
ANDROID_NDK_HOME="$LOCALAPPDATA/Android/Sdk/ndk/30.0.16248370" cargo ndk -t arm64-v8a clippy -p rm-ffi -p rm-core -p rm-adapters --all-targets --target-dir D:/Home/.tmp/claude/s/974148340171/scratchpad/target-android -- -D warnings
bash D:/code/rust-style-kit/skills/rust-style/scripts/apply.sh --check .
```

改了 `crates/ffi` 的 Task 再加：`bash android/build-rust.sh`，然后 `cd android && ./gradlew assembleDebug`；之后 `git status` 确认 `android/app/src/main/java/com/reviewmonitor/core/rm_ffi.kt`（被 .gitignore 忽略）以外没有生成文件混进来。

通过的标准：两条 fmt 无输出；两条 clippy 无 warning；`cargo test` 只允许 `powershell_id_is_enabled` 一个失败（本机环境问题，已知；Task 3 之后它在 `rm-adapters` 的 `windows_toast_notifier::tests` 里，之前在 `rm-core` 的 `notify::toast_notifier::tests`），其它全部通过；apply.sh 退出码 0；gradle `BUILD SUCCESSFUL`。

## 旧测试去向（重构阶段每条都要落地）

| 原位置（crates/core/src） | 新位置 | 怎么改 |
|---|---|---|
| text.rs `clean_text_strips_html_and_empty` | adapters meituan/text.rs | 原样 |
| schedule.rs 两条 | core monitoring/schedule.rs | 原样 |
| http_reply.rs `login_lost_detection` | adapters meituan/http_reply.rs | 原样 |
| review_key.rs 两条、rules.rs 三条、time_range.rs 三条 | core reviews/ 同名文件 | 原样 |
| stars.rs `star_bucket_rounds_half_down`、`fmt_star_drops_trailing_zero` | core reviews/stars.rs | 原样 |
| stars.rs `stars_in_each_band`、`band_for_picks_narrowest` | core browsing/star_band.rs | 原样 |
| notify/alert.rs 两条、activation.rs 五条 | 原处 | 原样 |
| notify/dispatcher.rs `flush_isolates_failures` | 原处 | 改用 `InMemoryReviewStore` |
| notify/toast_notifier.rs 两条 | adapters windows_toast_notifier.rs | 原样 |
| config.rs `defaults_match_spec`、`validate_rejects` | core config.rs | 原样 |
| config.rs `corrupt_file_falls_back`、`invalid_values_in_file_fall_back`、`partial_file_uses_defaults_for_rest`、`save_roundtrip` | adapters toml_config_store.rs | 改调 `TomlConfigStore` |
| credentials.rs `header_roundtrip` | core monitoring/credentials.rs | 原样 |
| credentials.rs `set_cookie_updates_and_expires` | 拆：adapters meituan/set_cookie.rs `parse_set_cookie_cases` + core `apply_cookie_updates` | 同一组输入 |
| credentials.rs `seal_roundtrip` | adapters sqlite_secret_store.rs `credentials_roundtrip_is_not_plaintext` | |
| list_page.rs 四条 | adapters meituan/list_json.rs | 改调 `parse_review_page` |
| feedback_page.rs `parse_page_with_replies`、`real_samples`（ignored） | adapters meituan/feedback_json.rs | 改调 `parse_feedback_page`；文档命令改 `-p rm-adapters` |
| filter_group.rs `groups_match_web` | core browsing/filter_group.rs | 原样 |
| filter_group.rs `body_uses_picked_or_default` | 拆：core feedback_query.rs `from_selection_uses_picked_or_default` + adapters request_body.rs `browse_list_body_carries_query` | 同一组输入 |
| reply.rs `reply_body_like_web` | 拆：core reply_content.rs `reply_content_rules` + adapters request_body.rs `reply_body_like_web` | |
| reply.rs `reply_outcome_like_web` | adapters meituan/reply_json.rs | 断言改成 `ReplyError` |
| store.rs 九条 | 八条进契约（见 Task 1），`outbox_survives_reopen` 留在 sqlite_review_store.rs | |
| poller.rs `whoami_and_pois_parsing` | adapters meituan/account_json.rs | 改调 `is_logged_in` / `parse_store_ids` |
| poller.rs `requests_carry_credentials` | 拆：adapters call.rs `requests_carry_credentials`（URL、请求头）+ core 同名（凭据交给来源） | |
| poller.rs `list_request_uses_window_and_poi` | 拆：core 同名（窗口、门店）+ adapters request_body.rs `poll_list_body_uses_window_and_store` | |
| poller.rs 其余 17 条 | core monitoring/poller.rs，名字不变（只有 `list_401_pauses_alerts_once_then_restores` 改名 `list_login_lost_pauses_alerts_once_then_restores`） | 改用 `InMemoryReviewSource`，见 Task 2 |
| app、ffi 里的测试 | 原处 | 只改 import |


---

### Task 1: 评价存储端口、rm-adapters、SQLite 适配器、契约测试

提交：`refactor(core): add review store port and sqlite adapter crate`

**Files:**
- Move（`git mv`）：`crates/core/src/{platform,review,review_key,rules,stars,time_range}.rs` → `crates/core/src/reviews/`；`crates/core/src/{poller,login,schedule,credentials}.rs` → `crates/core/src/monitoring/`
- Create: `crates/core/src/reviews/mod.rs`、`crates/core/src/monitoring/{mod,store_id,review_store,in_memory_review_store,review_store_contract}.rs`、`crates/core/src/notify/after_failure.rs`
- Create: `crates/adapters/Cargo.toml`、`crates/adapters/src/lib.rs`、`crates/adapters/src/sqlite_review_store.rs`
- Delete: `crates/core/src/store.rs`
- Modify: `Cargo.toml`（members 加 `"crates/adapters"`；`chrono = "0.4"` 去掉 `serde` feature，全仓没有 chrono 类型参与 serde）、`crates/core/Cargo.toml`（删 `rusqlite`；加 `[features] contract-tests = []`）、`crates/core/src/lib.rs`、`crates/core/src/notify/{mod,dispatcher}.rs`、`crates/core/src/monitoring/poller.rs`、`crates/app/Cargo.toml` / `crates/ffi/Cargo.toml`（加 `rm-adapters = { path = "../adapters" }`）、`crates/app/src/{main,harvest,webview}.rs`、`crates/ffi/src/lib.rs`（import 和打开存储）

**Interfaces:**
- Produces（`rm_core::monitoring`）：

```rust
pub struct StoreId(String);            // 门店 id；derive Debug, Clone, PartialEq, Eq, Hash
impl StoreId { pub fn as_str(&self) -> &str }
impl From<String> for StoreId

pub trait ReviewStore: Send {
    fn ingest(&mut self, reviews: &[Review], rules: &Rules, notifiers: &[&str], mode: IngestMode, now_ms: i64) -> Result<Vec<Review>, StoreError>;
    fn get_review(&self, key: &str) -> Result<Option<Review>, StoreError>;
    fn recent(&self, limit: u32, filter: ReviewFilter) -> Result<Vec<StoredReview>, StoreError>;
    fn unread_bad_count(&self) -> Result<u32, StoreError>;
    fn mark_read(&mut self, key: &str) -> Result<(), StoreError>;
    fn mark_unread(&mut self, key: &str) -> Result<(), StoreError>;
    fn mark_all_read(&mut self) -> Result<(), StoreError>;
    fn reclassify(&mut self, rules: &Rules) -> Result<(), StoreError>;
    fn due_outbox(&self, now_ms: i64) -> Result<Vec<OutboxItem>, StoreError>;
    fn mark_sent(&mut self, id: i64) -> Result<(), StoreError>;
    fn mark_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError>;
    fn outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError>;
    fn gave_up_count(&self) -> Result<u32, StoreError>;
    /// 上次取到的门店；没有、空串、读不懂都返回空
    fn cached_store_ids(&self) -> Result<Vec<StoreId>, StoreError>;
    /// 空切片 = 清掉缓存
    fn set_cached_store_ids(&mut self, ids: &[StoreId]) -> Result<(), StoreError>;
    fn get_state(&self, key: &str) -> Result<Option<String>, StoreError>;
    fn set_state(&mut self, key: &str, value: &str) -> Result<(), StoreError>;
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("评价数据库读写失败")]
    Backend { #[source] source: Box<dyn std::error::Error + Send + Sync> },
    #[error("发件项 {id} 不存在")]
    OutboxItemMissing { id: i64 },
}
pub enum IngestMode { Alert, Baseline }          // 原样搬
pub enum ReviewFilter { All, BadOnly }           // 原样搬
pub struct StoredReview { pub review: Review, pub is_bad: bool, pub read: bool, pub first_seen: DateTime<Local> }
pub struct OutboxItem { pub id: i64, pub review_key: String, pub notifier: String, pub attempts: u32 }
pub struct OutboxStatus { pub state: OutboxState, pub attempts: u32, pub next_at_ms: i64 }
pub enum OutboxState { Pending, Sent, GaveUp }   // as_str(): "pending" / "sent" / "gave_up"；impl FromStr（Err = UnknownOutboxState）

/// 内存实现。克隆出的句柄共享同一份数据，像同一个库文件被再次打开（测试里模拟重启用）
#[derive(Clone, Default)] pub struct InMemoryReviewStore { /* Arc<Mutex<…>> */ }
```

- Produces（`rm_core::notify`）：`pub const MAX_ATTEMPTS: u32 = 5;`、`pub enum AfterFailure { RetryAt { next_at_ms: i64 }, GiveUp }`、`impl AfterFailure { pub fn for_attempt(attempts: u32, now_ms: i64) -> Self }`（`attempts` 是算上这次失败后的累计次数；1→+1 分钟，2→+5，3→+15，4→+15，≥5→`GiveUp`）。两个存储实现都只调它，不再各写一份 `RETRY_MINUTES`。
- Produces（`rm_adapters`）：`pub struct SqliteReviewStore`，`pub fn open(path: &Path) -> Result<Self, StoreError>`、`pub fn open_in_memory() -> Result<Self, StoreError>`，`impl ReviewStore`。
- Produces（契约，`rm_core::monitoring::review_store_contract`，模块在 `monitoring/mod.rs` 里以 `#[cfg(any(test, feature = "contract-tests"))] pub mod review_store_contract;` 声明）：每个函数签名都是 `pub fn <名字>(store: &mut dyn ReviewStore)`，名字见步骤 3。
- Changes：`Dispatcher::flush(&self, store: &mut dyn ReviewStore, now_ms: i64) -> Result<FlushReport, StoreError>`；`Poller::new(config: Config, store: Box<dyn ReviewStore>, dispatcher: Dispatcher, now: Instant)`；`pub store: Box<dyn ReviewStore>`；`Poller::cached_pois` 改名 `cached_store_ids(&self) -> Vec<StoreId>`。

- [ ] **Step 1：先搬家，不改逻辑**

`git mv` 上面列的文件；`reviews/mod.rs`：私有子模块 + `pub use platform::Platform; review::Review; review_key::{InvalidReviewKey, ReviewKey}; rules::Rules; stars::{fmt_star, star_band_for, star_bucket, stars_in_band}; time_range::TimeRange;`。`monitoring/mod.rs`：`pub use poller::{PAGE_SIZE, Poller, Status}; login::Login; credentials::{Credentials, SESSION_COOKIE};`，`schedule` 私有。`lib.rs` 去掉搬走的 `pub mod`，加 `pub mod monitoring; pub mod reviews;`，保留 `pub use reviews::{Platform, Review, ReviewKey};`。core、app、ffi 里所有 `crate::xxx` / `rm_core::xxx` 路径跟着改（`rm_core::poller::Poller` → `rm_core::monitoring::Poller`，`rm_core::stars::fmt_star` → `rm_core::reviews::fmt_star` 等）。

Run: `cargo test --workspace --target-dir $T` — Expected：除 `powershell_id_is_enabled` 外全过（与改动前相同）。

- [ ] **Step 2：建 rm-adapters 空壳**

`crates/adapters/Cargo.toml`：`name = "rm-adapters"`、`version.workspace`、`edition.workspace`、`publish = false`、`description = "rm-core 的适配器：经营宝接口、SQLite、配置文件、加密、Windows 通知、企业微信"`、`[lints] workspace = true`；本 Task 的依赖：`rm-core = { path = "../core" }`、`rusqlite.workspace`、`serde_json.workspace`、`chrono.workspace`、`tracing.workspace`；`[dev-dependencies]`：`rm-core = { path = "../core", features = ["contract-tests"] }`、`tempfile.workspace`。后续 Task 按需加依赖，最终清单见 Task 3、4。`src/lib.rs` 只有 `pub mod sqlite_review_store;` 和 `pub use sqlite_review_store::SqliteReviewStore;`。

- [ ] **Step 3：写契约（先写测试）**

`review_store_contract.rs` 里把 `store.rs` 的测试改写成下面这些函数（断言照搬原测试，把 `Store::open_in_memory()` 换成参数 `store`）。这个模块在 `--all-features` 下不是测试代码：用 `expect("…")` 不用 `unwrap`，每个 `assert!` 带说明，每个函数的文档写 `# Panics`「实现不符合契约时」。

| 函数 | 来源 / 断言 |
|---|---|
| `ingest_dedupes_same_key` | 原 `dedupe_same_key_twice` |
| `same_id_on_two_platforms_is_distinct` | 原 `same_id_different_platform_is_distinct` |
| `read_flags_toggle_and_count` | 原 `mark_read_unread_toggles_and_counts` |
| `baseline_skips_outbox` | 原 `baseline_no_outbox` |
| `outbox_retries_then_gives_up` | 原 `outbox_retry_schedule`；状态断言改成 `OutboxState::Pending` / `OutboxState::GaveUp` |
| `outbox_rows_per_notifier` | 原 `multi_notifier_rows` |
| `existing_review_refreshes_replied` | 原 `existing_review_updates_replied_and_read` |
| `state_values_overwrite` | 原 `state_kv` |
| `reclassify_relabels_without_outbox`（新） | 入库 3.0★ 美团差评 → `reclassify`(阈值 2.0) → `recent(BadOnly)` 为空、`due_outbox` 条数不变 |
| `unknown_outbox_id_is_missing`（新） | `outbox_status(999)`、`mark_failed(999, …)`、`mark_sent(999)` 都是 `Err(StoreError::OutboxItemMissing { id: 999 })` |
| `cached_store_ids_roundtrip`（新） | 初始为空；写 `["1","2"]` 读回同序；写 `&[]` 后为空 |

- [ ] **Step 4：在 core 里对内存实现跑契约，看它失败**

`in_memory_review_store.rs` 的 `#[cfg(test)] mod tests`：每个契约函数一个同名 `#[test]`，形如 `fn ingest_dedupes_same_key() { review_store_contract::ingest_dedupes_same_key(&mut InMemoryReviewStore::default()); }`。另加 `clones_share_data`：A 克隆出 B，A `set_state("k","v")`，B 读到 `Some("v")`。

Run: `cargo test -p rm-core --target-dir $T in_memory_review_store` — Expected：编译失败（类型未定义）。

- [ ] **Step 5：实现端口类型、`AfterFailure`、`InMemoryReviewStore`**

内存实现按 `key` 存评价，`recent` 按 `add_time` 倒序取前 `limit` 条；发件项 id 从 1 自增；同一 `(review_key, notifier)` 只插一次（同 SQL 的 `UNIQUE`）。`after_failure.rs` 自带测试 `retry_schedule_is_1_5_15_15_then_give_up`。

Run: `cargo test -p rm-core --target-dir $T` — Expected：新增测试全过。

- [ ] **Step 6：SQLite 实现（先写测试）**

`sqlite_review_store.rs` 的测试：每个契约函数一个同名 `#[test]`，参数 `&mut SqliteReviewStore::open_in_memory().unwrap()`；原 `outbox_survives_reopen`（改调 `SqliteReviewStore::open`）；新 `reads_legacy_state_rows`：用 `rusqlite::Connection` 按旧建表语句建库，插 `state('pois','["10000001","20000002"]')`、`state('login_lost_notified','')`、一条 `status='sent'` 的 outbox 行，再 `SqliteReviewStore::open` —— `cached_store_ids()` 是那两个、`due_outbox(i64::MAX)` 为空、`get_state("login_lost_notified")` 是 `Some("")`。

实现：`store.rs` 的 `init` 建表语句**一字不改**搬过来（这就是兼容性），SQL 照搬；`rusqlite::Error` 用私有 `fn backend(error: rusqlite::Error) -> StoreError` 包成 `Backend`（孤儿规则不让写 `From`）；`mark_sent` / `mark_failed` / `outbox_status` 影响 0 行或 `QueryReturnedNoRows` 时返回 `OutboxItemMissing`；`status` 列与 `OutboxState` 用 `as_str` / `FromStr` 互转；`cached_store_ids` 读 state 键 `pois`（JSON 字符串数组，`serde_json` 解析，失败当空），`set_cached_store_ids` 写同样的 JSON，空切片写 `""`（与原 `forget_pois` 一致）。

Run: `cargo test -p rm-adapters --target-dir $T` — Expected：全过。

- [ ] **Step 7：Poller、Dispatcher 改用端口**

`Dispatcher::flush` 签名见上，逻辑不变。Poller 里 `Store` 换成 `Box<dyn ReviewStore>`；`state_number(store: &dyn ReviewStore, key: &str) -> Option<i64>`；门店缓存改走 `cached_store_ids` / `set_cached_store_ids`（`extract_pois` 的结果 `.map(StoreId::from)`）；`Step::List` 的 `poi: String` 改为 `store: StoreId`。凭据此时仍按原样存 state 键 `credentials`（Task 3 再换）。Poller 和 Dispatcher 的测试：`Store::open_in_memory()` → `InMemoryReviewStore::default()`；三个「重启」测试（`login_lost_alert_survives_restart`、`manual_logout_is_silent_and_rearms`、`set_cookie_in_replies_is_kept`）原来靠同一个数据库文件，改成每次「重启」传同一个 `InMemoryReviewStore` 的克隆。

- [ ] **Step 8：组合根接线，删旧代码**

app：`Store::open(&paths.db)?` → `Box::new(SqliteReviewStore::open(&paths.db)?)`；ffi `Inner::open` 同理（`directory.join("data.db")`）。删 `crates/core/src/store.rs`，core 的 `Cargo.toml` 删 `rusqlite`。

- [ ] **Step 9：跑标准验证（含安卓构建，ffi 改了）**

Expected：见「标准验证」通过标准。

- [ ] **Step 10：提交**

```bash
git add -A Cargo.toml Cargo.lock crates
git commit -F - <<'EOF'
refactor(core): add review store port and sqlite adapter crate

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
EOF
```

---

### Task 2: 评价来源 / 评价页端口、经营宝适配器、Poller 改用端口

提交：`refactor(core): move meituan http behind review source port`

**Files:**
- Create（core）：`monitoring/{review_source,in_memory_review_source}.rs`、`browsing/{mod,filter_group,star_band,feedback,feedback_query,merchant_console,reply_content}.rs`
- Create（adapters）：`src/meituan/{mod,site,call,http_request,http_reply,http_client,parse_error,text,list_json,feedback_json,account_json,request_body,reply_json,set_cookie,meituan_client}.rs`
- Move：`crates/core/tests/fixtures/` → `crates/adapters/tests/fixtures/`（`include_str!("../../tests/fixtures/mt_list.json")`）
- Delete（core）：`call.rs`、`client.rs`、`http_reply.rs`、`http_request.rs`、`list_page.rs`、`feedback_page.rs`、`parse_error.rs`、`text.rs`、`thread_transport.rs`、`transport.rs`、`site.rs`、`reply.rs`、根上的 `filter_group.rs`、`feedback.rs`
- Modify：`crates/core/Cargo.toml`（删 `ureq`）、`crates/core/src/lib.rs`、`monitoring/{mod,poller,credentials}.rs`、`reviews/{mod,stars}.rs`（`stars_in_band`、`star_band_for` 及私有的 `band_range`/`ScoreRange`/`all_scores` 搬到 `browsing/star_band.rs`）、`crates/adapters/{Cargo.toml,src/lib.rs}`（加 `ureq`、`thiserror`）、`crates/app/src/{main,webview,harvest}.rs`、`crates/ffi/src/lib.rs`

**Interfaces:**
- Consumes：Task 1 的 `StoreId`、`ReviewStore`。
- Produces（`rm_core::monitoring`，`review_source.rs`）：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct RequestId(pub u64);
#[derive(Debug, Clone, PartialEq)]
pub enum SourceRequest { CheckLogin, ListStores, ListReviews { platform: Platform, store: StoreId, window: TimeRange, page: u32 } }
#[derive(Debug, Clone, PartialEq)]
pub struct SourceReply { pub id: RequestId, pub outcome: Result<SourceData, SourceError>, pub cookie_updates: Vec<CookieUpdate> }
#[derive(Debug, Clone, PartialEq)]
pub enum SourceData { LoggedIn, LoggedOut, Stores(Vec<StoreId>), Reviews(ReviewPage) }
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewPage { pub total: u32, pub reviews: Vec<Review> }
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SourceError {
    #[error("登录已失效")] LoginLost,
    #[error("经营宝没有响应（超时）")] Timeout,
    #[error("连不上经营宝（网络错误）")] Network,
    /// 回了响应但不是要的数据；detail 是给人看的原因，不带平台名
    #[error("{detail}")] Unexpected { reason: UnexpectedReason, detail: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnexpectedReason { Status, Shape }   // as_str(): "http" / "shape"（拼 state 键 apierr:*，与旧值一致）
pub trait ReviewSource: Send {
    /// 立即返回；结果稍后从 drain 取
    fn submit(&self, id: RequestId, request: SourceRequest, credentials: &Credentials);
    fn drain(&self) -> Vec<SourceReply>;
}
```

- Produces（`monitoring/credentials.rs`）：`pub enum CookieUpdate { Set { name: String, value: String }, Remove { name: String } }`（derive Debug, Clone, PartialEq）；`Credentials::apply(&mut self, update: &CookieUpdate) -> bool`（有变化返回 true）；删 `apply_set_cookie`。
- Produces（`in_memory_review_source.rs`）：

```rust
/// 克隆出的句柄共享同一份状态：一份交给 Poller，一份留在测试里改预置
#[derive(Clone, Default)] pub struct InMemoryReviewSource { /* Arc<Mutex<…>> */ }   // 默认：未登录、无门店、无评价
pub struct SubmittedRequest { pub id: RequestId, pub request: SourceRequest, pub credentials: Credentials }
impl InMemoryReviewSource {
    pub fn log_in(&self);  pub fn log_out(&self);
    pub fn set_stores(&self, stores: Vec<StoreId>);
    pub fn add_reviews(&self, reviews: Vec<Review>);
    pub fn fail_next(&self, error: SourceError);              // 先进先出；不论哪种请求都回这个错
    pub fn renew_cookies(&self, updates: Vec<CookieUpdate>);  // 挂在下一个回音上
    pub fn go_silent(&self);  pub fn answer_again(&self);     // 收下请求但不回音（模拟超时）/ 恢复
    pub fn submitted(&self) -> Vec<SubmittedRequest>;
}
```

  回答规则（`submit` 时算好放进待取队列，静默时只记录）：有注入的错先回错；`CheckLogin` → 已登录 `LoggedIn` 否则 `LoggedOut`；未登录时 `ListStores` / `ListReviews` → `Err(LoginLost)`；`ListStores` → `Stores(预置门店)`；`ListReviews` → 该平台、`add_time` 落在 `[window.start_ms, window.end_ms]` 的评价按时间倒序，`total` = 条数，第 `page` 页取 `PAGE_SIZE` 条（不区分门店）。

- Produces（`rm_core::browsing`）：

```rust
pub struct Feedback { … } pub struct ReplyItem { … }           // 原 feedback.rs 原样
pub struct FilterGroup { … } pub fn filter_groups(platform: Platform) -> Vec<FilterGroup>   // 删 list_body
pub fn stars_in_band(platform: Platform, band: &str) -> Vec<u8>;
pub fn star_band_for(platform: Platform, band: &str, stars: &[u8]) -> String;
pub struct FeedbackQuery {
    pub platform: Platform, pub page: u32, pub page_size: u32,
    /// replyType / starType / sourceType / userType / timeType 五个键都有值（平台没有的组照网页发「全部」）
    pub filters: BTreeMap<&'static str, String>,
    pub time_range: TimeRange,
    /// 只看这几星；已排序、去重、只留 1..=5；空 = 不细筛
    pub stars: Vec<u8>,
}
impl FeedbackQuery {
    pub fn from_selection(platform: Platform, page: u32, page_size: u32, picked: &BTreeMap<String, String>, stars: &[u8], now: DateTime<Local>) -> Self;
    pub fn keeps(&self, feedback: &Feedback) -> bool;   // stars 为空或含 star_bucket(feedback.star)
}
pub const REPLY_MAX_CHARS: usize = 500;
pub struct ReplyContent(String);      // impl FromStr（先 trim）；as_str()
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidReply { #[error("回复内容不能为空")] Empty, #[error("最多 500 字，现在 {length} 字")] TooLong { length: usize } }
pub struct FeedbackPage { pub total: u32, pub items: Vec<Feedback> }
pub struct ConsoleReply<T, E> { pub outcome: Result<T, E>, pub cookie_updates: Vec<CookieUpdate> }
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReplyError { #[error(transparent)] Source(SourceError), #[error("{message}")] Rejected { message: String } }
pub trait MerchantConsole: Send + Sync {
    /// 阻塞到接口返回（最长 15 秒），在后台线程里调
    fn query_feedback(&self, query: &FeedbackQuery, store: &StoreId, credentials: &Credentials) -> ConsoleReply<FeedbackPage, SourceError>;
    fn reply(&self, key: ReviewKey, content: &ReplyContent, credentials: &Credentials) -> ConsoleReply<(), ReplyError>;
}
```

  `from_selection` 的算法照搬 ffi 现在的 `fetch_reviews` + `list_body`：`page.max(1)`；星级整理；`starType` = `star_band_for(platform, picked 的 starType 或 "全部", &stars)`；五个键先填「全部」、`timeType` 填「近30天」，再按 `filter_groups(platform)` 用 picked 里合法的值、否则组默认值覆盖；`time_range = TimeRange::for_time_type(filters["timeType"], now)`。

- Produces（`rm_core::monitoring::Poller`）：`pub fn pump(&mut self, source: &dyn ReviewSource, now: Instant, now_ms: i64)`（先 `drain` 全部交给私有 `on_reply`，再私有 `tick`）；`pub fn apply_cookie_updates(&mut self, updates: &[CookieUpdate])`（有变化就保存凭据）；`tick`、`on_reply` 改成私有。
- Produces（`rm_adapters::meituan`）：`pub struct MeituanClient`（`impl Default`、`impl ReviewSource`、`impl MerchantConsole`；字段 `HttpClient` + `mpsc::Sender<SourceReply>` + `Mutex<Receiver<SourceReply>>`，Mutex 是为了 `Sync`）；`pub use site::{BASE, START_URL};`。
- 适配器内部函数（都 `pub(crate)`，测试用）：

```rust
fn parse_set_cookie(line: &str, now_ms: i64) -> Option<CookieUpdate>;                       // set_cookie.rs
fn parse_review_page(platform: Platform, body: &str) -> Result<ReviewPage, ParseError>;      // list_json.rs（原 ListPage::from_json）
fn parse_feedback_page(platform: Platform, body: &str, now: DateTime<Local>) -> Result<FeedbackPage, ParseError>;  // feedback_json.rs
fn is_logged_in(body: &str) -> bool;              // account_json.rs（原 whoami_ok 去掉 error/status 判断，那两条移到 interpret）
fn parse_store_ids(body: &str) -> Vec<StoreId>;   // account_json.rs（原 extract_pois）
fn poll_list_body(store: &StoreId, window: TimeRange, page: u32) -> String;   // request_body.rs（原 Poller::call_for 里的 JSON，pageSize = PAGE_SIZE）
fn browse_list_body(query: &FeedbackQuery, store: &StoreId) -> String;        // filters 五键 + pageNo/pageSize/poiId/startTime/endTime
fn reply_body(key: ReviewKey, content: &ReplyContent) -> String;              // 原 reply_body 去掉校验
fn reply_outcome(status: Option<u16>, body: &str) -> Result<(), ReplyError>;  // reply_json.rs，失败都是 Rejected，文案不变
fn interpret(request: &SourceRequest, reply: &HttpReply) -> Result<SourceData, SourceError>;            // meituan_client.rs
fn interpret_feedback(platform: Platform, reply: &HttpReply, now: DateTime<Local>) -> Result<FeedbackPage, SourceError>;
fn interpret_reply(reply: &HttpReply) -> Result<(), ReplyError>;
```

  `HttpReply` 去掉 `request_id` 字段，`HttpClient::call(&self, request: &HttpRequest) -> HttpReply`（原 `Client`，15 秒超时、4xx/5xx 不当错误，都不变）。

  **`interpret` 的判定顺序（决定行为不变的关键）：**

| 请求 | 规则（自上而下，先命中先返回） |
|---|---|
| 任意 | `reply.error == Some(Timeout)` → `Err(Timeout)`；`Some(Network)` → `Err(Network)` |
| `CheckLogin` | `status == 200 && is_logged_in(body)` → `LoggedIn`；否则 `LoggedOut`（不返回 Err） |
| `ListStores` | `status == 200` 且 `parse_store_ids` 非空 → `Stores`；`reply.is_login_lost()` → `LoginLost`；`status != 200` → `Unexpected { Status, "门店接口返回 HTTP {status}" }`；否则 `Unexpected { Shape, "门店接口没有返回门店" }` |
| `ListReviews` | `status == 200` 且 `parse_review_page` 成功 → `Reviews`；`is_login_lost()` → `LoginLost`；`status != 200` → `Unexpected { Status, "评价接口返回 HTTP {status}" }`；否则 `Unexpected { Shape, "评价接口：{parse_error}" }` |
| `query_feedback` | 网络错同上；`is_login_lost()` → `LoginLost`；`status != 200` → `Unexpected { Status, "经营宝返回错误（HTTP {status}）" }`；解析失败 → `Unexpected { Shape, parse_error.to_string() }` |
| `reply` | 网络错 → `ReplyError::Source(..)`；`is_login_lost()` → `Source(LoginLost)`；其余交给 `reply_outcome` |

  所有回音的 `cookie_updates` = `reply.set_cookie` 逐条 `parse_set_cookie(line, Local::now().timestamp_millis())` 后去掉 `None`。

- [ ] **Step 1：核心新类型（先写测试）**

`credentials.rs` 新测试 `apply_cookie_updates`：从 `from_header("a=1; b=2", "")` 出发，`Set a=9` → true；再来一次 → false；`Set c=3` → true；`Remove b` → true；`Remove c` → true；`header() == "a=9"`；`Remove zzz` → false。`in_memory_review_source.rs` 测试：`answers_by_preset_data`（CheckLogin 两种状态；未登录时列表回 `LoginLost`；门店回预置值）、`pages_reviews_by_window`（45 条美团评价、窗口外 1 条：第 1 页 20 条、`total == 45`、第 3 页 5 条；点评 0 条）、`fail_next_and_silence`（注入的错只用一次；`go_silent` 后 `drain` 为空但 `submitted` 有记录）。`feedback_query.rs`：`from_selection_uses_picked_or_default`（原 `body_uses_picked_or_default` 的输入，断言改看 `filters` / `time_range` / `page`）、`keeps_only_selected_stars`。`reply_content.rs`：`reply_content_rules`（`"  谢谢支持  "` → `"谢谢支持"`；`" \n "` → `Empty`；500 个「好」通过；501 个 → `TooLong { length: 501 }`，错误文本含 `501`）。

Run: `cargo test -p rm-core --target-dir $T` — Expected：编译失败。然后实现上面 Interfaces 列的核心部分，再跑一次 — Expected：新测试通过。

- [ ] **Step 2：经营宝适配器（先搬测试）**

按「旧测试去向」把解析、请求、回复相关测试搬进 `meituan/` 对应文件并改调新函数名；新增：`parse_set_cookie_cases`（原 `set_cookie_updates_and_expires` 的每条输入：`"a=9; Path=/; Domain=.meituan.com; HttpOnly"` → `Set a=9`；`"c=3; Max-Age=3600"` → `Set`；`"b=; Max-Age=0"` → `Remove b`；`"c=x; Expires=Thu, 01 Jan 1970 00:00:01 GMT"` 在 `now_ms = 5_000` → `Remove c`；`"garbage"` → `None`）；`poll_list_body_uses_window_and_store`（`poiId == "10000001"`、`starType == "全部"`、`pageSize == 20`、`startTime`/`endTime` 等于窗口）；`browse_list_body_carries_query`；`interpret_check_login`、`interpret_list_stores`、`interpret_list_reviews`、`interpret_feedback_errors`、`interpret_reply_errors` —— 每张表行一条断言（输入用原测试里的 `WHO`、`POIS`、`LOGIN_HTML`、fixtures、`{"status":303,"message":"您尚未登录"}`、`{"code":500,"msg":"系统繁忙"}`）。

实现：原文件原样搬，改函数签名、删 `request_id`；`MeituanClient` 的 `submit` 在新线程里 `call` → `interpret` → 发进通道（同原 `ThreadTransport`），`drain` 用 `try_iter`；`query_feedback` / `reply` 在调用方线程同步发。

Run: `cargo test -p rm-adapters --target-dir $T` — Expected：全过。

- [ ] **Step 3：Poller 改用 `ReviewSource`，测试改写**

`Step::List { platform, store, page }` → `SourceRequest::ListReviews { window: cycle.window, .. }`；`Step::Pois` → `ListStores`；`Step::Whoami` → `CheckLogin`。删 `whoami_ok`、`extract_pois`、`call_for`、`serde_json`。回音处理规则（与旧逻辑逐条对应）：

| 当前步骤 | 回音 | 处理 |
|---|---|---|
| 任意 | `Err(Timeout)` / `Err(Network)` | `fail(now, now_ms, "timeout" / "network", "接口没有响应（超时）" / "连不上经营宝（网络错误）")` |
| `CheckLogin` | `Ok(LoggedIn)` | 原 whoami 成功分支（置已登录、`settle_login_lost`、有 `verify` 就按它 `fail`） |
| `CheckLogin` | 其它 | `enter_login_lost` |
| `ListStores` | `Ok(Stores(ids))` 且非空 | 写缓存、排列表步骤 |
| `ListStores` | `Err(LoginLost)` | `enter_login_lost` |
| `ListStores` | 其它 | `step_failed(now, now_ms, "pois", "没取到门店列表")` |
| `ListReviews` | `Ok(Reviews(page))` | 原入库、翻页分支 |
| `ListReviews` | `Err(LoginLost)` | `enter_login_lost` |
| `ListReviews` | `Err(Unexpected { reason, detail })` | `step_failed(now, now_ms, reason.as_str(), format!("{} {detail}", platform.label()))` |
| `ListReviews` | 其它 `Ok` | 同上，按 `Shape`、`"评价接口：返回了意外的数据"` |
| 掉线探测 | `Ok(LoggedIn)` | `login_restored`；其它一律保持掉线 |

`step_failed(&mut self, now: Instant, now_ms: i64, kind: &str, detail: String)` 去掉 `reply` 参数和 `is_login_lost` 判断（适配器已判）。所有回音（含掉线状态、过期的）先 `apply_cookie_updates`，与旧逻辑一致。

测试 Harness：`poller`、`source: InMemoryReviewSource`、`store: InMemoryReviewStore`、`now`、`now_ms`、`alerts`；`fn new() -> Harness`（`with_store` 一个新库，再 `set_credentials(COOKIE, "UA/1")`）；`fn with_store(store, alerts) -> Harness`（来源 `log_in()`、门店 `["10000001"]`、调 `seed`，但不交 cookie）；`fn restart(&self) -> Harness`（同一 store、source 的克隆新建 Poller）；`fn advance(&mut self, seconds: u64)`（拨钟后 `pump`）；`fn run_cycle(&mut self)`（反复 `advance(4)` 直到 `!status.busy`，50 次没完就 panic）；`fn lose(&mut self)`（`source.log_out()`，`advance(4)` 直到 `Login::Out`，最多 10 次）；`fn last_request(&self) -> SubmittedRequest`；`fn titles(&self)`。`seed`：美团 7 条星级 `[1.0, 0.5, 3.0, 5.0, 4.0, 4.5, 5.0]`、点评 2 条 `[2.5, 4.0]`，发布时间都在 `now_ms` 前 1–7 小时内。

17 条原测试逐条改写，断言意图不变；HTTP 形状的断言换成业务形状：「最后一个请求是 mt」→ `ListReviews { platform: Meituan, .. }`；「回 401 / HTML」→ `source.fail_next(SourceError::LoginLost)` 或 `source.log_out()`；「回 `{"code":500}`」→ `fail_next(Unexpected { reason: Shape, detail: "评价接口：x".into() })`；超时 → `go_silent()`；网络错 → `fail_next(Network)`；Set-Cookie → `renew_cookies(vec![Set _lxsdk=2, Set fresh=1])`；`stale_reply_ignored` 直接调私有 `on_reply` 喂 `RequestId(999)`。`list_401_pauses_alerts_once_then_restores` 改名 `list_login_lost_pauses_alerts_once_then_restores`。外加 core 版 `requests_carry_credentials`（第一个请求是 `ListStores`，其 `credentials.header() == "_lxsdk=1; com.sankuai.meishi.fe.kdb-bsid=abc"`、`user_agent == "UA/1"`；第二个是 `ListReviews { platform: Meituan, store: "10000001", page: 1, .. }`）和 `list_request_uses_window_and_poi`（窗口长 `48 * 3_600_000`）。`first_cycle_is_baseline_then_new_review_alerts` 的「4 条差评」来自 seed；第二轮 `add_reviews` 一条 1★ 点评（发布于当时 1 分钟前），断言 `titles() == ["点评 1★ 新差评"]`。`paginates_by_total` 换成预置 45 条美团评价，断言依次请求第 1、2、3 页，然后是点评。

Run: `cargo test -p rm-core --target-dir $T poller` — Expected：全过。

- [ ] **Step 4：组合根接线，删旧文件**

app：`ThreadTransport::default()` → `MeituanClient::default()`；主循环里的 drain + tick 换成 `poller_ref.pump(&source, now, now_ms())`；`webview.rs` 的 `BASE`、`START_URL` 改从 `rm_adapters::meituan` 取。ffi：`Inner.net` → `source: MeituanClient`，`tick` 改调 `pump`；`Engine.client` → `console: MeituanClient`；删 `direct`，`fetch_reviews` / `reply_review` 改成：锁内取 `has_credentials`（没有 → 「还没登录」）、`cached_store_ids().first()`（没有 → 「还没取到门店，等第一次检查完成再试」）、`FeedbackQuery::from_selection(.., BROWSE_PAGE_SIZE, ..)`、凭据克隆；锁外调 `console`；再上锁 `apply_cookie_updates`，结果是 `LoginLost` 时 `check_now`。错误文案不变：`LoginLost` →「登录已失效，正在重新检查登录」，`Timeout` →「经营宝没有响应（超时），稍后再试」，`Network` →「连不上经营宝，检查一下网络」，`Unexpected` → `detail`，`Rejected` → `message`，`InvalidReply` → 它的文本，编号不对 →「评价编号不对」（校验顺序：编号、内容、登录，同现在）。`scanned` 取过滤前的条数，`items` 用 `query.keeps` 过滤。导出的函数签名一个不改。删上面列的 core 文件，core 的 `Cargo.toml` 删 `ureq`。

- [ ] **Step 5：跑标准验证（含安卓构建）**

导出接口没变，Kotlin 不用改；`./gradlew assembleDebug` 成功即可。

- [ ] **Step 6：提交**

```bash
git add -A Cargo.toml Cargo.lock crates
git commit -F - <<'EOF'
refactor(core): move meituan http behind review source port

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
EOF
```

---

### Task 3: 密钥保管、配置、Windows 通知进适配器；架构测试；核心去掉外部依赖

提交：`refactor(core): move secrets, config and toast into adapters`

**Files:**
- Create（core）：`monitoring/{secret_store,in_memory_secret_store}.rs`、`config_store.rs`、`tests/architecture.rs`
- Create（adapters）：`src/{sqlite_secret_store,dpapi,toml_config_store,windows_toast_notifier}.rs`
- Create（app）：`crates/app/src/channels.rs`
- Delete（core）：`notify/toast_notifier.rs`
- Modify（core）：`Cargo.toml`、`lib.rs`、`config.rs`、`reviews/platform.rs`、`monitoring/{mod,credentials,poller}.rs`、`notify/{mod,notifier,dispatcher}.rs`
- Modify：`crates/adapters/{Cargo.toml,src/lib.rs}`、`crates/app/src/main.rs`、`crates/ffi/src/lib.rs`

**Interfaces:**
- Produces（`rm_core::monitoring`）：

```rust
pub trait SecretStore: Send {
    /// 没有、空串、解不开（换了 Windows 用户、数据损坏）都是 Ok(None)
    fn load_credentials(&self) -> Result<Option<Credentials>, SecretError>;
    /// 空的凭据 = 清掉
    fn save_credentials(&mut self, credentials: &Credentials) -> Result<(), SecretError>;
}
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("读写密钥存储失败")] Storage { #[source] source: Box<dyn std::error::Error + Send + Sync> },
    #[error("加密失败")] Seal { #[source] source: Box<dyn std::error::Error + Send + Sync> },
}
/// 克隆共享同一份数据
#[derive(Clone, Default)] pub struct InMemorySecretStore { /* Arc<Mutex<…>> */ }
```

  `Poller::new(config: Config, store: Box<dyn ReviewStore>, secrets: Box<dyn SecretStore>, dispatcher: Dispatcher, now: Instant)`；读写失败只记日志（读失败当没有凭据），与原来一致。`Credentials` 去掉 serde derive、`seal`、`unseal`、`hex`、`unhex`、`mod sys`。

- Produces（`rm_core::config_store`）：

```rust
pub trait ConfigStore: Send {
    /// 文件不存在 → 默认值；损坏或不合法 → 默认值 + 警告，原文件备份为 config.toml.bad
    fn load(&self) -> LoadedConfig;
    /// 先校验，再原子写入（临时文件 + 改名）
    fn save(&self, config: &Config) -> Result<(), ConfigError>;
}
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{}", .problems.join("；"))] Invalid { problems: Vec<String> },
    #[error("写配置文件失败：{source}")] Storage { #[source] source: Box<dyn std::error::Error + Send + Sync> },
}
```

  `Config` 及各段去掉 serde derive、删 `load_or_default` / `save`；`validate`、`rules()`、`Default`、`LoadedConfig`、`KNOWN_NOTIFIERS` 留在 `config.rs`。`Platform` 去掉 serde derive。

- Produces（`rm_core::notify`）：

```rust
pub trait Notifier: Send + Sync {
    fn id(&self) -> &'static str;
    fn send(&self, alert: &Alert) -> Result<(), NotifyError>;
}
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// 对方明确拒绝（企业微信 errcode≠0、HTTP 非 200、手机没有通知权限）
    #[error("{reason}")] Rejected { reason: String },
    /// 没送到（网络、超时、系统接口出错）
    #[error("{reason}")] Unreachable { reason: String },
}
```

  删 `Dispatcher::build`（它要认识适配器，挪到组合根）。发件箱 `last_error` 存 `error.to_string()`。

- Produces（`rm_adapters`）：`pub enum SecretSealing { #[cfg(windows)] Dpapi, Plain }`；`SqliteSecretStore::open(path: &Path, sealing: SecretSealing) -> Result<Self, SecretError>`；`#[derive(Clone)] TomlConfigStore::new(path: PathBuf) -> Self`；`WindowsToastNotifier`（原 `ToastNotifier`，`id() == "toast"`）及 `POWERSHELL_APP_ID`、`set_app_id`、`app_id_enabled`、`toast_xml`；`dpapi.rs`：`pub(crate) fn protect(data: &[u8]) -> Result<Vec<u8>, windows::core::Error>`、`pub(crate) fn unprotect(data: &[u8]) -> Option<Vec<u8>>`（原 `sys` 模块搬来，`#![expect(unsafe_code, …)]` 和 SAFETY 注释原样）。
- Produces（app）：`channels::build_dispatcher(config: &Config) -> Dispatcher`（`notify.enabled` 含 `"toast"` 就加 `WindowsToastNotifier::default()`；其它 id 记 warn 忽略）。

- [ ] **Step 1：密钥保管端口（先写测试）**

core：`in_memory_secret_store.rs` 测试 `roundtrip_and_clear`（存了能读、存空的读回 `None`、克隆看得到）。Poller 测试的 Harness 加 `secrets: InMemorySecretStore`，`restart` 传它的克隆；`set_cookie_in_replies_is_kept` 末尾「库里不是明文」那条断言改成 `harness.secrets.load_credentials().unwrap().unwrap().header().contains("fresh=1")`（明文与否由适配器测试管）。`manual_logout_is_silent_and_rearms` 的「退出后库里的 cookie 也清掉了」改看 `secrets.load_credentials() == Ok(None)`。

adapters：`sqlite_secret_store.rs` 测试——
- `credentials_roundtrip_is_not_plaintext`：两种封装（`Dpapi` 仅 Windows）各存 `from_header("bsid=秘密; x=1", "Mozilla/5.0")` 后读回相等；直接查 state 表 `credentials` 的值不含 `bsid`。
- `saved_credentials_use_old_json_layout`：存 `cookies {a: 1}`、UA `"UA"`；取 state 值解十六进制（Dpapi 再 `unprotect`）后字节等于 `{"cookies":{"a":"1"},"user_agent":"UA"}`。
- `reads_credentials_sealed_by_old_version`：直接往 state 写旧版格式 `hex(protect(br#"{"cookies":{"com.sankuai.meishi.fe.kdb-bsid":"x"}}"#))`（Plain 不 protect），`load_credentials` 得到 `session() == "x"`、`user_agent == ""`。
- `undecryptable_value_is_none`：`"zz"`、`"abc"`、合法十六进制但解不开 → `Ok(None)`。
- `empty_credentials_clear_the_value`：存空凭据后 state 值为 `""`，读回 `None`。
- `shares_database_with_review_store`：同一个临时 `data.db` 先开 `SqliteReviewStore` 再开 `SqliteSecretStore`，各写各的，重开后都在。

Run: `cargo test -p rm-core -p rm-adapters --target-dir $T` — Expected：编译失败。

- [ ] **Step 2：实现密钥保管**

state 键沿用 `credentials`；值 = 十六进制小写（原 `hex`）( 封装 ( JSON ) )，JSON 用适配器私有的 `#[derive(Serialize, Deserialize)] struct StoredCredentials { cookies: BTreeMap<String, String>, #[serde(default)] user_agent: String }`（字段顺序决定旧版能读）。`SqliteSecretStore::open` 执行 `CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT NOT NULL)`（与评价存储同一句）。解不开时 `tracing::warn!` 后返回 `Ok(None)`。Poller 改用 `secrets`，删 `CREDENTIALS_KEY`。组合根：app `SqliteSecretStore::open(&paths.db, SecretSealing::Dpapi)?`，ffi `SecretSealing::Plain`（安卓原来就是十六进制明文），都在打开评价存储**之后**开。

Run: 同上 — Expected：全过。

- [ ] **Step 3：配置端口和 toml 适配器（先搬测试）**

`corrupt_file_falls_back`、`invalid_values_in_file_fall_back`、`partial_file_uses_defaults_for_rest`、`save_roundtrip` 搬进 `toml_config_store.rs`，改调 `TomlConfigStore::new(path).load()` / `.save(&config)`；`save_roundtrip` 里「非法配置不写盘」断言改成 `matches!(store.save(&config), Err(ConfigError::Invalid { .. }))`。新增 `saved_file_keeps_field_names`：默认配置保存后文本含 `[poll]`、`interval_minutes = 3`、`[rules]`、`platforms = ["meituan", "dianping"]`、`[notify]`、`enabled = ["toast"]`。

实现：私有 serde 结构 `ConfigFile { poll: PollSection, rules: RulesSection, notify: NotifySection }`，各段 `#[serde(default)]`，`Default` 由 `Config::default()` 转来（默认值只在核心写一份）；`#[serde(rename_all = "lowercase")] enum PlatformName { Meituan, Dianping }`；`impl From<&Config> for ConfigFile`、`impl From<ConfigFile> for Config`。读写、`.bad` 备份、警告文案、`.toml.tmp` 改名全部照原 `Config::load_or_default` / `save`。

- [ ] **Step 4：通知端口错误类型、Windows 通知进适配器**

`NotifyError` 落地；Dispatcher 测试里的 `Fake` 改返回 `Err(NotifyError::Unreachable { reason: "down".into() })`。`toast_notifier.rs` 搬成 `windows_toast_notifier.rs`（两条测试原样，`ToastNotifier` 改名），`windows::core::Error` 映射为 `Unreachable { reason: format!("系统通知出错：{e}") }`。ffi 的 `HostNotifier` 返回 `Rejected { reason: "系统通知没有发出（可能没有通知权限）".into() }`。app：建 `channels.rs`（测试 `toast_follows_config`：`enabled = ["toast"]` → `ids() == ["toast"]`；`[]` → 空），`Dispatcher::build` 的调用全换成 `channels::build_dispatcher`；关窗提示改成 `WindowsToastNotifier::default().send(&alert)`，失败 `warn!`；`toast_notifier::{app_id_enabled, set_app_id}` 改从 `rm_adapters::windows_toast_notifier` 取。`Config::load_or_default` / `save` 的调用改成 app 持有的 `TomlConfigStore`（保存回调里用它的克隆）、ffi `Inner` 的 `config_store: TomlConfigStore`（替换 `config_path`）。

- [ ] **Step 5：核心依赖清干净**

`crates/core/Cargo.toml` 的 `[dependencies]` 只剩 `thiserror`、`chrono`、`rand`、`tracing`（删 `anyhow`、`serde`、`serde_json`、`toml`、`windows` 及 `[target.'cfg(windows)'.dependencies]` 段；`[dev-dependencies]` 整段删掉——`tempfile` 已无人用）；保留 `[features] contract-tests = []`。`crates/adapters/Cargo.toml` 最终依赖：`rm-core`、`thiserror`、`chrono`、`serde`、`serde_json`、`toml`、`rusqlite`、`tracing`、`ureq`，`[target.'cfg(windows)'.dependencies] windows = { version = "0.62", features = ["Data_Xml_Dom", "UI_Notifications", "Win32_Foundation", "Win32_Security_Cryptography"] }`；dev：带 `contract-tests` 的 `rm-core`、`tempfile`。

- [ ] **Step 6：架构测试**

把 `D:/code/rust-style-kit/skills/rust-hexagonal/template/architecture.rs` 复制成 `crates/core/tests/architecture.rs`，只改「按项目改这里」和 `OUTER_CRATES`：

```rust
const OUTER_CRATES: &[&str] = &[
    "axum", "actix_web", "tower", "tower_http", "hyper", "http", "reqwest", "sqlx", "diesel", "sea_query",
    "sea_orm", "redis", "async_nats", "rdkafka", "aws_sdk_s3", "tonic", "utoipa",
    "ureq", "rusqlite", "windows", "windows_sys", "serde", "serde_json", "toml", "slint", "wry", "uniffi", "tray_icon",
];
const CORE_MANIFEST: Option<&str> = Some("Cargo.toml");
const RULES: &[Rule] = &[Rule {
    root: "src",
    except: &[],
    crates: OUTER_CRATES,
    reason: "核心只放领域类型、端口、用例：外部依赖进 crates/adapters",
}];
```

（数组按 rustfmt 的结果一行一个。）路径相对 `crates/core`，所以是 `"Cargo.toml"` 和 `"src"`。

Run: `cargo test -p rm-core --test architecture --target-dir $T` — Expected：`core_manifest_has_no_outer_dependencies`、`sources_follow_dependency_rules` 两条通过。再临时建一个不挂进模块树的 `crates/core/src/probe.rs`，内容一行 `use serde::Serialize;`（不参与编译，但架构测试会扫到）跑一次，Expected：`sources_follow_dependency_rules` 失败并指出 `src/probe.rs:1`；删掉这个文件。

- [ ] **Step 7：跑标准验证（含安卓构建）**

- [ ] **Step 8：提交**

```bash
git add -A Cargo.toml Cargo.lock crates
git commit -F - <<'EOF'
refactor(core): move secrets, config and toast into adapters

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
EOF
```

- [ ] **Step 9：人工兼容检查（交给用户，不阻塞后续 Task）**

执行者**不要**关掉或替换用户正在跑的差评监控，也不要碰 `%APPDATA%\review-monitor`。把下面的步骤原样交给用户：备份 `%APPDATA%\review-monitor` → 右键托盘退出旧版 → `cargo build --release -p review-monitor --target-dir D:/Home/.tmp/claude/s/974148340171/scratchpad/target` 后运行该目录下 `release/review-monitor.exe` → 确认顶部是「已登录」、列表还在、没有弹任何旧差评或「需要重新登录」→ 退出，再运行旧版 exe，确认旧版也是已登录（验证可以退回）。

---

### Task 4: 企业微信群提醒

提交：`feat(notify): add wecom group alerts`

**Files:**
- Create（core）：`notify/{webhook_url,message_template}.rs`
- Create（adapters）：`src/wecom_notifier.rs`
- Modify（core）：`notify/{mod,alert,dispatcher}.rs`、`config.rs`、`monitoring/{review_store,in_memory_review_store,review_store_contract,secret_store,in_memory_secret_store,poller}.rs`
- Modify（adapters）：`src/{lib,sqlite_review_store,sqlite_secret_store,toml_config_store}.rs`
- Modify（app）：`src/{main,channels}.rs`、`ui/{settings,app}.slint`
- Modify（ffi）：`src/lib.rs`（`kind_name` 换成 `AlertKind::as_str`，输出不变）

**Interfaces:**
- Produces（`rm_core::notify`）：

```rust
pub const WEBHOOK_PREFIX: &str = "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=";
/// 企业微信群机器人地址。Debug 手写，只打 masked()，免得进日志
#[derive(Clone, PartialEq, Eq)] pub struct WebhookUrl(String);
impl FromStr for WebhookUrl { type Err = InvalidWebhookUrl; }   // 先 trim；必须以 WEBHOOK_PREFIX 开头；key 非空、只含 ASCII 字母数字和 '-'
impl WebhookUrl { pub fn as_str(&self) -> &str; pub fn key_tail(&self) -> &str; /* key 末 4 个字符 */ pub fn masked(&self) -> String; /* "…" + key_tail */ }
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("机器人地址不对：应为 https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=… 的形式")]
pub struct InvalidWebhookUrl;

pub const DEFAULT_TEMPLATE: &str = "【新差评】{平台} {星级}★\n门店：{门店}\n时间：{时间}\n内容：{内容}";
pub const PLACEHOLDERS: [&str; 5] = ["{平台}", "{星级}", "{时间}", "{内容}", "{门店}"];
pub const WECOM_TEXT_MAX_BYTES: usize = 2048;
pub const TEMPLATE_MAX_BYTES: usize = 1024;
#[derive(Debug, Clone, PartialEq, Eq)] pub struct MessageTemplate(String);   // Default = DEFAULT_TEMPLATE
impl FromStr for MessageTemplate { type Err = InvalidTemplate; }             // 只用 trim 判空，内容原样保存
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidTemplate { #[error("消息模板不能为空")] Empty, #[error("消息模板太长：最多 1024 字节，现在 {bytes} 字节")] TooLong { bytes: usize } }
impl MessageTemplate { pub fn as_str(&self) -> &str; pub fn render(&self, alert: &Alert) -> String }

// alert.rs
pub struct Alert { /* 原字段 */ pub content: Option<String>, pub store_name: Option<String> }   // 新增两个字段；system() 都给 None
impl Alert { pub fn test_message(now: DateTime<Local>) -> Alert }
impl AlertKind { pub fn as_str(self) -> &'static str }   // "new_bad_review" / "login_lost" / "login_restored" / "api_error"（与 ffi 现有 kind_name 相同）
impl FromStr for AlertKind { type Err = UnknownAlertKind; }

// dispatcher.rs
pub fn system(&self, store: &mut dyn ReviewStore, alert: &Alert, now_ms: i64);   // 替换原 system(&self, alert)
```

  `from_review` 填 `content: Some(review.content.clone())`、`store_name` = 非空的 `poi_name` 否则 `None`；标题、正文、截断规则不变（Toast 不受影响）。`test_message`：`kind NewBadReview`、`platform Some(Meituan)`、`star Some(1.0)`、`time Some(now)`、`title "差评监控：测试消息"`、`body "这是一条测试消息"`、`content Some("这是一条测试消息，看到它说明企业微信群提醒已接通。")`、`store_name Some("测试门店")`、`review_key None`。

  `render`：`alert.platform` 为 `Some`（新差评）时替换占位符——`{平台}` = `platform.label()`，`{星级}` = `fmt_star(star)`，`{时间}` = `time.format("%m-%d %H:%M")`，`{内容}` = `content`（空或缺 → 「（无文字）」），`{门店}` = `store_name`（缺 → 「未知门店」）；不认识的 `{xx}` 原样留着。系统消息不用模板，是 `format!("{title}\n{body}")`。最后统一压到上限：

```text
full = 填充(内容全文)
若 full.len() ≤ 2048：返回 full
二分找最大的 n（0..=内容字符数），使 填充(内容前 n 个字符 + "…").len() ≤ 2048；找到就返回它
仍放不下（模板本身太长或 {内容} 出现多次）：取 填充("…") 在 ≤ 2045 字节处最近的字符边界截断，再加 "…"
```

- Produces（`rm_core::config`）：`pub const MENTION_ALL: &str = "所有人";`；

```rust
pub struct NotifyConfig { pub enabled: Vec<String>, pub wecom: WeComConfig }
/// config.toml 的 [notify.wecom] 段。机器人地址不在这里（经 SecretStore 加密存）
pub struct WeComConfig { pub enabled: bool, pub mention_mobiles: Vec<String>, pub template: String }
impl Default for WeComConfig { /* enabled: false, mention_mobiles: vec![], template: DEFAULT_TEMPLATE */ }
impl WeComConfig { pub fn validate(&self) -> Result<(), Vec<String>> }
```

  校验（不论开关，`Config::validate` 把它的错误接在后面）：每个手机号是恰好 11 个 ASCII 数字，或等于 `MENTION_ALL`，否则「要 @ 的手机号「{m}」不对：应为 11 位数字，或填「所有人」」；`template.parse::<MessageTemplate>()` 的错误文本原样收进来。`KNOWN_NOTIFIERS` 仍然只有 `"toast"`。

- Produces（`SecretStore` 新增）：`fn load_wecom_webhook(&self) -> Result<Option<WebhookUrl>, SecretError>;`（没有、解不开、解出来不是合法地址 → `Ok(None)`）、`fn save_wecom_webhook(&mut self, webhook: &WebhookUrl) -> Result<(), SecretError>;`。SQLite 实现：state 键 `wecom_webhook`，值 = 十六进制(封装(地址的 UTF-8))。
- Produces（`ReviewStore` 新增，`review_store.rs` 里加 `pub struct SystemOutboxItem { pub id: i64, pub notifier: String, pub alert: Alert, pub attempts: u32 }`）：

```rust
fn enqueue_system(&mut self, notifier: &str, alert: &Alert, now_ms: i64) -> Result<i64, StoreError>;   // pending、attempts 0、next_at = now_ms
fn due_system_outbox(&self, now_ms: i64) -> Result<Vec<SystemOutboxItem>, StoreError>;               // 按 id 升序；alert 用 Alert::system(kind, title, body) 还原
fn mark_system_sent(&mut self, id: i64) -> Result<(), StoreError>;
fn mark_system_failed(&mut self, id: i64, now_ms: i64, error: &str) -> Result<(), StoreError>;        // 规则同 mark_failed（AfterFailure）
fn system_outbox_status(&self, id: i64) -> Result<OutboxStatus, StoreError>;
// gave_up_count 改为两张表放弃条数之和
```

  SQLite 在 `init` 的建表语句末尾**追加**（旧表语句一字不动）：

```sql
CREATE TABLE IF NOT EXISTS system_outbox(
  id INTEGER PRIMARY KEY AUTOINCREMENT, notifier TEXT NOT NULL, kind TEXT NOT NULL,
  title TEXT NOT NULL, body TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0,
  next_at INTEGER NOT NULL, last_error TEXT);
```

  `kind` 列存 `AlertKind::as_str()`；读回时不认识的值按 `AlertKind::ApiError`（只影响点通知去哪）。

- Produces（`rm_adapters::wecom_notifier`）：

```rust
pub struct WeComNotifier { /* ureq::Agent（5 秒总超时、4xx/5xx 不当错误）、endpoint、key_tail、mention_mobiles、template */ }   // 不 derive Debug
impl WeComNotifier {
    pub const ID: &'static str = "wecom";
    pub fn new(webhook: &WebhookUrl, mention_mobiles: Vec<String>, template: MessageTemplate) -> Self;
    #[cfg(test)] fn with_endpoint(endpoint: String, mention_mobiles: Vec<String>, template: MessageTemplate) -> Self;   // 测试指向本机模拟服务；key_tail 取 endpoint 里 key= 之后的末 4 位
}
impl Notifier for WeComNotifier { /* id() == Self::ID */ }
```

  请求：POST，`Content-Type: application/json`，体 `{"msgtype":"text","text":{"content":<render 结果>,"mentioned_mobile_list":[…]}}`；`mentioned_mobile_list` 只在新差评且手机号非空时出现，`"所有人"` 换成 `"@all"`；系统消息不带这个键。结果：传输层超时 → `Unreachable { "企业微信没有响应（超时 5 秒）" }`；其它传输错 → `Unreachable { "连不上企业微信（网络错误）" }`；HTTP 非 200 → `Rejected { "企业微信返回 HTTP {status}" }`；正文不是带 `errcode` 的 JSON → `Rejected { "企业微信返回的不是预期的内容" }`；`errcode != 0` → `Rejected { "企业微信拒绝：{errcode} {errmsg}" }`。**任何错误文本都不拼 ureq 的错误、不拼地址**；要打日志只打 `key_tail`。
- Produces（app）：`channels::build_dispatcher(config: &Config, webhook: Option<&WebhookUrl>) -> Dispatcher`：先按 `notify.enabled` 加 toast；`notify.wecom.enabled` 时有地址就加 `WeComNotifier::new(webhook, mention_mobiles.clone(), template.parse().unwrap_or_default())`，没有就 `warn!("企业微信群提醒已开启，但没有可用的机器人地址，已跳过")`。

- [ ] **Step 1：核心领域（先写测试）**

`webhook_url.rs`：`parses_valid_and_trims`（`" https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abcd-1234 \n"` 通过，`key_tail() == "1234"`，`masked() == "…1234"`）、`rejects_other_urls`（`http://` 开头、`key=` 后为空、别的域名、key 里有空格 → `Err(InvalidWebhookUrl)`）、`debug_shows_only_key_tail`（key `secretkey-0001`：`format!("{url:?}")` 含 `0001`、不含 `secretkey`）。`message_template.rs`：`default_template_renders_review`（点评、2.5★、`2026-11-10 19:49`、内容「菜凉了」、门店「江边店」→ 恰好 `"【新差评】点评 2.5★\n门店：江边店\n时间：11-10 19:49\n内容：菜凉了"`）、`empty_fields_have_fallbacks`（内容空 →「（无文字）」，无门店 →「未知门店」）、`system_alert_ignores_template`、`unknown_placeholder_is_kept`、`template_rules`（`"  "` → `Empty`；1025 字节 → `TooLong { bytes: 1025 }`；1024 字节通过）、`render_truncates_on_char_boundary`（内容「差」×1000、「😀」×600 各一次：结果 `len() <= 2048`、`> 2048 - 8`、以「…」结尾、含「门店：」；1024 字节的纯文字模板里放三个 `{内容}` 时也 `<= 2048`）。`alert.rs`：`kind_names_roundtrip`（四种 `as_str` → `parse` 回来相等；`"x".parse::<AlertKind>()` 是 `Err`）、`from_review_keeps_full_content`。`config.rs`：`wecom_defaults`（关、无手机号、默认模板、`validate()` 通过）、`wecom_validation`（`["13800000000", "所有人"]` 通过；`"1380000000"`、`"1380000000a"`、全角「１３８０００００００」、空模板各产生一条错误）。

Run: `cargo test -p rm-core --target-dir $T` — Expected：编译失败 → 实现 → 全过。

- [ ] **Step 2：配置文件 `[notify.wecom]`（先写测试）**

`toml_config_store.rs` 新测试：`file_without_wecom_section_disables_wecom`（写入旧版格式的完整文件——即 README 里那段，不含 wecom——读回 `wecom == WeComConfig::default()`、无警告）、`wecom_section_roundtrips`（开、手机号两个、含换行的模板，保存后文本含 `[notify.wecom]`，读回相等）、`wecom_is_never_listed_in_notify_enabled`（`wecom.enabled = true` 保存后用 `toml::Value` 解析，`notify.enabled == ["toast"]`）、`saved_file_has_no_webhook`（保存后文本不含 `qyapi`）。实现：`NotifySection` 加 `wecom: WeComSection { enabled, mention_mobiles, template }`，带 `#[serde(default)]`。

- [ ] **Step 3：密钥保管存地址（先写测试）**

`sqlite_secret_store.rs`：`webhook_roundtrip_is_not_plaintext`（存后读回相等；state 值不含 `qyapi`）、`unreadable_webhook_is_none`（state 值 `"zz"` → `None`；封装后的 `"not a url"` → `None`）。`in_memory_secret_store.rs`：`webhook_roundtrip`。

- [ ] **Step 4：系统消息发件箱（先写契约）**

契约新增 `system_outbox_keeps_alert_text`（入队 `LoginLost` 提醒，`due_system_outbox(now)` 取回的 `alert.kind` / `title` / `body` / `notifier` 相同）、`system_outbox_retries_then_gives_up`（同 `outbox_retries_then_gives_up` 的时间表）、`gave_up_count_includes_system_outbox`（各放弃一条 → 2）、`unknown_system_outbox_id_is_missing`；内存、SQLite 两边各加同名 `#[test]`。SQLite 另加 `system_outbox_is_added_to_legacy_database`（用旧建表语句建的库里放一条 review 和一条 state，`open` 后 `system_outbox` 表存在、旧数据都在）。Dispatcher 新测试：`system_alert_failure_is_retried_later`（渠道 good / bad：`system(&mut store, &alert, NOW)` 后 good 收到 1 次、bad 试过 1 次；`due_system_outbox(NOW)` 为空，`due_system_outbox(NOW + 60_000)` 只有 bad 一条、`attempts == 1`；`flush(&mut store, NOW + 60_000)` 后 bad 收到第 2 次、good 仍是 1 次）。

实现：`Dispatcher::system` 对每个渠道 `enqueue_system`（失败就 `warn!` 并直接 `send` 一次，退回旧行为），然后立即处理到期的系统发件项（Windows 通知因此照旧马上弹）；`flush` 先发评价发件箱、再发系统发件箱，`FlushReport` 两边合计。Poller 里三处 `dispatcher.system(..)` 改传 `self.store.as_mut()` 和 `now_ms`；`settle_login_lost` 增加 `now_ms: i64` 参数（调用处都有）。

- [ ] **Step 5：企业微信适配器（先写测试）**

`wecom_notifier.rs` 测试用本机模拟服务：私有 `fn serve_once(status: u16, body: &'static str) -> (String, mpsc::Receiver<String>)`——`TcpListener::bind("127.0.0.1:0")`，后台线程接一个连接，读到 `\r\n\r\n` 再按 `Content-Length` 读完请求体，回 `HTTP/1.1 {status}` + `Content-Type: application/json` + `Content-Length` + `Connection: close` + body，把请求体送进通道；返回的 endpoint 形如 `http://127.0.0.1:{port}/cgi-bin/webhook/send?key=secretkey-0001`。

- `sends_text_with_mentions`：回 `{"errcode":0,"errmsg":"ok"}`；手机号 `["13800000000", "所有人"]`；发 `Alert::from_review(..)` → `Ok(())`，请求体解析后 `msgtype == "text"`、`text.content` 等于 `template.render(&alert)`、`text.mentioned_mobile_list == ["13800000000", "@all"]`。
- `system_alert_mentions_nobody`：发 `Alert::system(LoginLost, ..)`，请求体里没有 `mentioned_mobile_list`。
- `errcode_is_failure`：回 `{"errcode":93000,"errmsg":"invalid webhook url"}` → `Err(Rejected { .. })`，文本含 `93000`。
- `http_error_is_failure`：回 500 → `Err(Rejected)`，文本含 `500`。
- `unreachable_is_failure`：绑一个端口再关掉，往那里发 → `Err(Unreachable { .. })`。
- `errors_never_contain_key`：上面三种失败的 `to_string()` 都不含 `secretkey`。

Run: `cargo test -p rm-adapters --target-dir $T wecom` — Expected：先编译失败，实现后全过。

- [ ] **Step 6：组合根和设置页**

`channels.rs` 测试：`adds_wecom_when_enabled`（开 + 有地址 → `ids() == ["toast", "wecom"]`）、`skips_wecom_without_webhook`（开 + `None` → `["toast"]`）、`wecom_off_means_no_channel`。

`settings.slint` 在「推送渠道」之后加一节 `Section { title: "企业微信群"; … }`，新属性 / 回调（`SettingsPage` 上）：`in-out property <bool> wecom-on`、`in-out property <string> wecom-webhook`（新粘贴的地址，空 = 沿用已保存的）、`in property <string> wecom-webhook-hint`（「已设置（…1234）」/「未设置」，当输入框占位文字）、`in-out property <string> wecom-mobiles`（一行一个）、`in-out property <string> wecom-template`、`in property <string> wecom-test-message`、`in property <bool> wecom-test-ok: true`、`in property <bool> wecom-testing: false`、`callback wecom-test()`。控件：开关用 `Toggle`；地址用 std-widgets 的 `LineEdit`；手机号、模板用 `TextEdit`，模板下方一行字「可用占位符：{平台} {星级} {时间} {内容} {门店}」；按钮 `PillButton { text: "发一条测试消息"; enabled: !root.wecom-testing; }`，结果文字在按钮右边（成功 `Theme.good`、失败 `Theme.bad`）。「Windows 系统通知」那行的 hint 改成「电脑右下角弹窗」。`app.slint` 照现有写法转发：`s-wecom-on`、`s-wecom-webhook`、`s-wecom-webhook-hint`、`s-wecom-mobiles`、`s-wecom-template`、`wecom-test-message`、`wecom-test-ok`、`wecom-testing`、`callback test-wecom()`（`wecom-test => { root.test-wecom(); }`）。

`main.rs`：启动时另开一个 `SqliteSecretStore::open(&paths.db, SecretSealing::Dpapi)?` 给设置页用（放 `Rc<RefCell<…>>`；Poller 手里那个是另一个连接，同一个库），`load_wecom_webhook()` 的结果（出错当 `None` 并 `warn!`）存进 `Rc<RefCell<Option<WebhookUrl>>>`，传给 `build_dispatcher`；`settings_to_ui` / `settings_from_ui` 加 wecom 字段（手机号：按行切、`trim`、去掉空行；模板原样）。保存：① 地址框非空就 `parse::<WebhookUrl>()`，失败 →「没有保存：{错误}」；② 开着但既没有新地址也没有已存地址 →「没有保存：开启企业微信群提醒前，请先填写机器人地址」；③ 有新地址先 `save_wecom_webhook`（失败 →「没有保存：{错误}」）；④ `config_store.save`；⑤ 用新地址或已存地址 `build_dispatcher` 并 `set_config`，清空地址框，hint 更新为 `masked()`。测试按钮：用表单里的值（地址框空就用已存地址，都没有 →「请先填写机器人地址」；`WeComConfig::validate` 不过 → 错误用「；」连起来）；置 `wecom-testing`，在 `std::thread::spawn` 里 `WeComNotifier::new(..).send(&Alert::test_message(Local::now()))`，用 `slint::invoke_from_event_loop` + `ui.as_weak()` 回到界面：成功「测试消息已发出，请到群里查看」，失败「测试失败：{错误}」，最后清 `wecom-testing`。测试消息不进发件箱。

- [ ] **Step 7：跑标准验证（含安卓构建）**

另外 `cargo build -p review-monitor --target-dir $T` 确认 Slint 界面能编。**不要**在本机直接运行程序看界面：单实例互斥量会把它转给用户正在跑的那个实例，界面检查交给用户（下一步）。

- [ ] **Step 8：提交**

```bash
git add -A Cargo.lock crates
git commit -F - <<'EOF'
feat(notify): add wecom group alerts

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
EOF
```

- [ ] **Step 9：人工验收（交给用户）**

用户在企业微信里建内部群 → 群设置添加群机器人 → 复制 Webhook 地址；退出正在跑的旧版后运行新版，在设置页「企业微信群」粘贴地址、填自己的手机号、点「发一条测试消息」：群里收到按模板渲染的测试消息、自己被 @；保存后界面只显示「已设置（…末 4 位）」，`config.toml` 里没有地址；拔网线后点测试，约 5 秒内显示「测试失败：连不上企业微信…」或超时提示，界面不卡。

---

### Task 5: 文档

提交：`docs: describe hexagonal layout and wecom alerts`

**Files:**
- Modify：`README.md`、`AGENTS.md`、`dist/说明.md`

- [ ] **Step 1：README.md**

「数据目录」表：`data.db` 的说明补上「另有系统消息发件箱、加密保存的企业微信机器人地址」。「配置」的 toml 示例在 `[notify]` 后加：

```toml
[notify.wecom]                  # 企业微信群提醒（只有 Windows 版）；机器人地址不在这里，加密存在 data.db
enabled = false
mention_mobiles = ["13800000000"]   # 要 @ 的人的手机号；写 "所有人" 就是 @所有人
template = "【新差评】{平台} {星级}★\n门店：{门店}\n时间：{时间}\n内容：{内容}"
```

并在示例下的重试说明里加一句：掉线、恢复、接口连续失败这些系统消息也按同样规则重试，企业微信里不 @ 人。「代码结构」整段按「完成后的文件结构」重写（`crates/core` 只有领域、端口、用例、内存实现；`crates/adapters` 是经营宝、SQLite、配置、加密、通知的实现；app、ffi 是组合根）。「新增推送渠道」改成：在 `crates/adapters/src/` 新建 `impl Notifier`，在 `crates/app/src/channels.rs` 的 `build_dispatcher`（安卓在 `crates/ffi`）登记；要进 `notify.enabled` 的渠道才登记 `KNOWN_NOTIFIERS`。测试一行补 `cargo test -p rm-core --test architecture`。

- [ ] **Step 2：AGENTS.md**

开头一段改成三层：`crates/core`（纯 Rust：领域、端口、用例、内存实现）、`crates/adapters`（外部依赖）、`crates/app` / `crates/ffi`（组合根）；写明架构遵循 rust-hexagonal skill，`crates/core/tests/architecture.rs` 守分层。安卓 clippy 命令加 `-p rm-adapters`。例外清单新增两条（rust-hexagonal 的「内存实现」一行）：
- `ConfigStore`、`MerchantConsole` 没有内存实现：配置只在组合根读写一次，评价页的查询没有核心用例要测；写了没人用（本项目的取舍）。
- 契约测试模块 `review_store_contract` 靠 feature `contract-tests` 对适配器 crate 公开，不在 `cfg(test)` 里：SQLite 实现在另一个 crate，只能这样调到同一组函数（本项目的取舍）。

- [ ] **Step 3：dist/说明.md**

「设置」一节后加「企业微信群提醒（可选）」：建内部群 → 添加群机器人 → 复制地址 → 设置页粘贴、填手机号（一行一个，「所有人」= @所有人）、改模板 → 发测试消息 → 保存。说明：只在店里常开的那台电脑上开；掉线、恢复、检查连续失败也会发到群里但不 @ 人；企业微信暂时发不出去会按 1/5/15/15 分钟重试 5 次。

- [ ] **Step 4：检查并提交**

Run: `git diff --stat` — Expected：只有这三个文件。然后：

```bash
git add README.md AGENTS.md dist/说明.md
git commit -F - <<'EOF'
docs: describe hexagonal layout and wecom alerts

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
EOF
```

完成后停下，把五个本地提交列给用户；推送、开 PR 要用户另外批准。
