# 六边形架构重构 + 企业微信群提醒 设计

- 日期：2026-12-09
- 状态：待用户审阅（已过一轮实施者视角的审读，问题已在第 7、11 节补上决定）
- 依据：rust-style-kit 的 `rust-style`、`rust-hexagonal` 两份 skill（c2987e6）；调研报告 `docs/reports/免费个人微信群机器人方案.md`

## 1. 为什么做

1. **六边形重构**：rust-style-kit 新增了 `rust-hexagonal` 规范。本项目连经营宝接口、SQLite、Windows 通知、DPAPI，接下来还要连企业微信，正属于它管的范围。现在 `crates/core` 名为核心，却直接依赖 ureq、rusqlite、windows、toml，并且认识 HTTP 状态码和经营宝 JSON。用户选择按规范完整改（方案 A）。
2. **企业微信群提醒**：发现新差评时，往一个企业微信内部群发模板消息并 @ 指定的人。由店里一台常驻开机的空闲电脑上的 Windows 版负责发送。个人微信群的方案在调研后放弃：没有免费的官方渠道，非官方方案和微信 2026-12-03 公告冲突。

## 2. 目标 / 不做 / 反目标

**目标**
- 核心（`crates/core`）只剩纯 Rust：领域类型、端口、用例、内存实现。外部依赖全部进新的 `crates/adapters`。
- 架构测试守住分层；评价存储有内存与 SQLite 两个实现，跑同一套契约测试。
- 重构阶段**行为不变**：现有测试全部保留（可以迁移、改写断言的写法，但测的行为不变），Windows 与安卓都能编、能跑。
- 企业微信：设置页可配置机器人地址、要 @ 的人（手机号）、消息模板、开关，带「发一条测试消息」。

**不做**
- 不改界面框架（继续 Slint），不改安卓的界面。
- 安卓版不加企业微信（两端各自轮询，都发会重复）。
- 不做个人微信群、不做多个群、不做图片/卡片消息。

**反目标（做到了也算失败）**
- 核心里出现 ureq、rusqlite、windows、serde、toml 等外部 crate。
- 机器人地址完整出现在界面、日志、config.toml 明文里。
- 重构后用户需要重新登录、丢了已提醒记录或重复提醒旧差评。

## 3. 约束

- 风格：rust-style（clippy/fmt 全绿、命名、文件跟类型走、无 bool 参数、无元组返回）。
- 架构：rust-hexagonal 的「交付前逐条过」表。本项目是**应用**：持有端口用 `Box<dyn Port>` / `Arc<dyn Port>`，启动时按平台选实现。代码全是同步的（主线程定时 tick），端口是普通 trait，不需要 `async_trait`。
- 数据兼容：`data.db` 现有表结构、state 键（`last_success`、`initialized`、`pois`、`login_lost_notified`、`credentials`、`apierr:*`）、`config.toml` 字段名不变；旧版存下的 DPAPI 加密 cookie 要能读。
- 提交：只做本地提交，按步骤分开（见第 9 节）；推送单独申请。

## 4. 方案对比（已选 A）

| 方案 | 做法 | 取舍 |
|---|---|---|
| **A. 完整六边形（已选）** | 端口按业务语义定义（评价来源、评价存储、通知、密钥保管、配置），HTTP/JSON/SQLite/WinRT/DPAPI/toml 全部进适配器 crate | 核心不再认识 HTTP 和经营宝 JSON；轮询状态机要改成调评价来源端口，测试改写量大 |
| B. 只挪依赖 | 把 ureq/rusqlite/windows/toml 挪走，`Transport` 保留 HTTP 形状 | 架构测试能过，但核心仍认识 HTTP 状态码、请求头、经营宝 JSON，违反「请求体/响应体在适配器」 |

适配器放独立 crate（不是 core 里的 `adapters/` 目录）：有两个组合根（Windows 程序、安卓 Engine），独立 crate 时核心的 `Cargo.toml` 里根本没有这些依赖，编译器直接挡住。

## 5. 新结构

```
crates/core/            rm-core：纯 Rust（依赖只留 thiserror、chrono、rand、tracing 这类无 I/O 的）
  tests/architecture.rs 架构测试（rust-hexagonal 模板），CORE_MANIFEST 指向本 crate 的 Cargo.toml
  src/
    review/             平台、评价、去重键、差评规则、星级
    monitoring/         轮询用例 Poller、调度、时间窗、登录状态；端口：评价来源、评价存储、密钥保管
    browsing/           评价页查询与回复用例；筛选项（领域知识）、回复内容规则
    notify/             Alert、通知端口 Notifier、发件箱分发 Dispatcher、消息模板
    config/             Config 领域类型与校验、配置端口
    activation.rs       review-monitor:// 链接
crates/adapters/        rm-adapters：所有外部依赖
  meituan/              经营宝 HTTP 客户端（ureq）、请求拼装、响应 JSON 结构与解析、掉线判断
  sqlite_review_store.rs
  toml_config_store.rs
  dpapi_secret_store.rs（Windows） / plain_secret_store.rs（安卓）
  windows_toast_notifier.rs（Windows）
  wecom_notifier.rs     企业微信（新）
crates/app/             Windows 组合根（main.rs）+ Slint 界面 + WebView 登录
crates/ffi/             安卓组合根（Engine）
```

子模块文件名按 rust-style「跟主要类型走」，例如 `monitoring/review_source.rs`（端口 + 它的错误类型）、`monitoring/in_memory_review_store.rs`。上面只列模块，具体文件由实施计划定。

## 6. 端口

### 6.1 评价来源（轮询用，非阻塞）

现在的 Poller 是「主线程 tick：发请求 → 后台线程跑 → 下一拍收回复」。保留这个节奏，只把请求和回复从 HTTP 形状换成业务形状：

```rust
pub trait ReviewSource {
    /// 立即返回；结果稍后从 drain 取。credentials 是这次请求要带的登录凭据
    fn submit(&self, id: RequestId, request: SourceRequest, credentials: &Credentials);
    fn drain(&self) -> Vec<SourceReply>;
}
pub enum SourceRequest { CheckLogin, ListStores, ListReviews { platform, store: StoreId, window: TimeRange, page: u32 } }
pub struct SourceReply { pub id: RequestId, pub outcome: Result<SourceData, SourceError>, pub cookie_updates: Vec<CookieUpdate> }
pub enum SourceData { LoggedIn, LoggedOut, Stores(Vec<StoreId>), Reviews(ReviewPage) }
pub enum SourceError { LoginLost, Timeout, Network, Unexpected { detail: String } }
```

- 适配器负责：拼 URL/请求头/请求体（原 `call.rs`、`http_request.rs`）、发请求（原 `client.rs`、`thread_transport.rs`）、解析 JSON（原 `list_page.rs` 里的解析、whoami、门店解析）、把 401 / 正文 303 判成 `LoginLost`（原 `HttpReply::is_login_lost`），把其它看不懂的响应判成 `Unexpected`。
- 核心保留的业务规则：`Unexpected` 时先问一次 `CheckLogin` 再决定是掉线还是接口出错（原 `step_failed`）、翻页、首次基线、退避、掉线提醒只发一次、会话变了清门店缓存。
- `CookieUpdate`（接口续发的 cookie）由适配器从 Set-Cookie 解析出来，核心按它更新 `Credentials` 并保存。
- 内存实现：`InMemoryReviewSource`，可以预置门店、评价、登录状态、注入错误；Poller 的测试改用它（原 `FakeNet` 按 HTTP 回 JSON 的写法改成回业务数据）。

### 6.2 评价页（安卓用，阻塞）

```rust
pub trait MerchantConsole {
    fn query_feedback(&self, query: &FeedbackQuery, store: &StoreId, credentials: &Credentials) -> Result<FeedbackPage, SourceError>;
    fn reply(&self, key: ReviewKey, content: &ReplyContent, credentials: &Credentials) -> Result<(), ReplyError>;
}
```
筛选组、默认值、星级细筛、回复字数规则是领域知识，留在核心；拼请求体（原 `list_body`、`reply_body`）、解析（原 `FeedbackPage::from_json`、`reply_outcome`）进适配器。同一个适配器类型同时实现 `ReviewSource` 和 `MerchantConsole`。

### 6.3 评价存储

`ReviewStore` 端口，方法与现在的 `Store` 一一对应（ingest、发件箱、已读、重新分类、state 键值），错误是自己的 `StoreError` 枚举，SQLite 错误装进 source。
- `InMemoryReviewStore`：正式实现，放核心。
- `SqliteReviewStore`：适配器，表结构不变。
- 契约测试：核心提供 `pub fn review_store_contract(store: &mut dyn ReviewStore)` 一组函数（现在 `store.rs` 里的测试搬过来），核心测试对内存实现调用，适配器测试对 SQLite 实现调用。

### 6.4 密钥保管

```rust
pub trait SecretStore {
    fn load(&self, name: SecretName) -> Result<Option<String>, SecretError>;
    fn save(&self, name: SecretName, value: Option<&str>) -> Result<(), SecretError>;
}
pub enum SecretName { Credentials, WeComWebhook }
```
- Windows：DPAPI 加密后存进 `data.db` 的 state 表（键沿用 `credentials`，新增 `wecom_webhook`）。安卓：明文存（应用私有目录，和现在一样）。
- 端口直接收发 `Credentials`（`load_credentials` / `save_credentials`）和企业微信地址字符串；**存储格式沿用现在的 JSON**（适配器里用自己的 serde 结构体转换），这样新旧版本可以互相读，退回旧版不用重新登录。

### 6.5 配置

`Config` 是领域类型，不再 derive serde；校验在核心。`ConfigStore` 端口 `load() -> LoadedConfig` / `save(&Config)`；`TomlConfigStore` 适配器里有自己的 toml 结构体（字段名与现在完全一致），损坏回退和 `.bad` 备份逻辑搬到适配器。

### 6.6 通知

`Notifier` 端口已存在（`id()` + `send(&Alert)`），留在核心 `notify/`；`WindowsToastNotifier`、`WeComNotifier` 是适配器，安卓的 `HostNotifier` 留在 ffi。`Dispatcher::build(&[String])` 这种「按名字造渠道」的工厂挪到组合根（它要认识适配器）。

## 7. 企业微信群提醒

**配置（Config 新增，config.toml 新增 `[notify.wecom]` 段，老文件没有这段时默认关闭）**
- `enabled`：开关，**只写在 `[notify.wecom]` 段里，不加进 `notify.enabled`**。旧版的配置校验会把不认识的渠道名判为错误并整份回退默认值，这样做才能保证退回旧版时设置不丢。组合根看到 `wecom.enabled` 就加上这个渠道。
- 机器人地址：**不进 config.toml**，经 `SecretStore` 加密存。界面只显示「已设置（…末 4 位）」，要改就整段重新粘贴。
- `mention_mobiles`：要 @ 的手机号列表；特殊值「所有人」对应企业微信的 `@all`。
- `template`：消息模板，占位符 `{平台}`、`{星级}`、`{时间}`、`{内容}`、`{门店}`；有默认模板。

**校验**（核心）：地址必须以 `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=` 开头；手机号 11 位数字；模板非空、渲染后不超过企业微信文本消息上限 2048 字节（超了截断正文并加「…」）。

**发什么**
- 新差评：按模板渲染，带 `mentioned_mobile_list`。
- 掉线（需要重新登录）、已恢复、接口连续失败：固定文案，**不 @ 人**（用户确认：掉线也要让群里知道，因为那台电脑平时没人看）。
- **系统消息也要可靠送达**：现在系统消息走 `Dispatcher::system`，只发一次，失败就丢。改成进一张**新增的** `system_outbox` 表（id、渠道、kind、标题、正文、状态、次数、下次时间、最后错误），重试规则同差评发件箱（1/5/15/15 分钟，5 次放弃）。只**新增**表，现有表不动，旧版打开这个库不受影响。Windows 通知照旧立即弹出，失败才进重试。
- **发送不进后台线程**：`Notifier` 端口保持同步，`WeComNotifier` 的 HTTP 超时设 5 秒。只有网络坏时，主线程每条最多停 5 秒；这台电脑平时无人操作，可以接受。改成非阻塞要重写通知端口和发件箱，不划算。

**模板渲染**在核心（`notify/message_template.rs`），纯字符串处理，有单元测试。

**适配器** `WeComNotifier`：POST `{"msgtype":"text","text":{"content":…,"mentioned_mobile_list":[…]}}`；返回 `errcode != 0` 当作失败（发件箱按 1/5/15 分钟重试，5 次放弃，沿用现有机制）。日志里地址只打印 `key=` 后 4 位。测试用本机起一个最小 TCP 服务模拟企业微信，检查请求体和 errcode 处理。

**界面**（Windows 设置页新增「企业微信群」一节）：开关、地址输入框、@ 手机号（多行，一行一个）、模板（多行，下方列出可用占位符）、「发一条测试消息」按钮。测试消息在后台线程发，不卡界面，结果（成功 / 企业微信返回的错误信息）显示在按钮旁边；测试不进发件箱。

## 8. 测试与验证

- 核心：现有单元测试迁移；新增模板渲染、配置校验、内存来源驱动的 Poller 测试。
- 契约：`ReviewStore` 内存 / SQLite 两个实现跑同一套。
- 适配器：经营宝响应解析沿用现有 fixtures（`tests/fixtures/*.json`）；企业微信用本机模拟服务。
- 架构测试：`cargo test -p rm-core --test architecture`。OUTER_CRATES 在模板基础上加 `ureq`、`rusqlite`、`windows`、`windows_sys`、`serde`、`serde_json`、`toml`、`slint`、`wry`、`uniffi`、`tray_icon`。
- 每步都过：fmt（含 nightly 三项）、Windows 与安卓目标 clippy `-D warnings`、全部测试、`apply.sh --check`、安卓 `assembleDebug`。
- 兼容：用现有版本生成一份带登录 cookie（DPAPI）、已提醒记录的 `data.db` 和 `config.toml`，重构后的程序打开它：登录状态还在、不重复提醒。
- 人工验收（需要用户）：建企业微信内部群和机器人，在设置页填地址和手机号，点测试按钮，被 @ 的人收到提醒。

## 9. 交付步骤（每步一个本地提交，行为不变的在前）

1. `refactor`：建 `crates/adapters`，评价存储端口 + 内存实现 + SQLite 适配器 + 契约测试。
2. `refactor`：评价来源 / 评价页端口，经营宝 HTTP 适配器，Poller 改用端口。
3. `refactor`：密钥保管、配置、Windows 通知进适配器；组合根接线；架构测试；核心 Cargo.toml 去掉外部依赖。
4. `feat`：企业微信渠道（核心模板与配置 + 适配器 + 设置页）。
5. `docs`：README、AGENTS.md（例外清单若有新增）、使用说明。

## 10. 留给实施者决定的

- 各端口方法的确切签名、子模块里的文件划分（遵守 rust-style 的文件规则）。
- `InMemoryReviewSource` 的预置/注入接口怎么设计最方便写测试。
- `Credentials` 的新字符串格式细节。

## 11. 我替用户做的决定（可改）

用户在 2026-12-09 的对话里已同意下面前四条和「掉线也发群」；第五条随方案 A 一起选定。

- 只有 Windows 版有企业微信设置（避免两端重复发）。
- 用手机号 @ 人；支持「所有人」。
- 机器人地址加密存、界面只显示末 4 位。
- 掉线 / 恢复 / 接口连续失败也发到群里，不 @ 人。
- 适配器放独立 crate `crates/adapters`。

实施者视角审读后补的决定（我做的，理由见上文对应位置）：
- 系统消息进新增的 `system_outbox` 表重试，不丢（第 7 节）。
- 通知同步发送，企业微信超时 5 秒（第 7 节）。
- 支持退回旧版：cookie 存储格式不变、企业微信开关只在自己那一段（第 6.4、7 节）。
- 在新分支 `refactor/hexagonal-and-wecom` 上做（从当前 HEAD 拉出）。
