# 差评监控（review-monitor）

监控自家门店在美团、大众点评上的新差评，有新差评就弹系统通知（Windows、安卓）。监控全程只读；安卓版的评价页可以回复评价，但只在你亲手点「发送」并确认后才发，程序不会自动回复。

数据来源是美团经营宝网页版（`ecom.meituan.com`）的评价页：程序里嵌了一个浏览器，你在里面登录一次，之后程序直接在后台按间隔调用评价列表接口（登录后从内嵌浏览器取一份 cookie 存在本机，Windows 上加密保存；实测这几个接口不需要页面里的签名参数）。

只监控你自己的门店、用你自己的账号；纯本地运行，没有服务器，数据不上传。Windows 版和安卓版各自独立（各自登录、各自检查、各自提醒）。

## 安卓版

源码在 `android/`（Kotlin + Compose 界面，检查逻辑复用 `crates/core` 和 `crates/adapters`，通过 `crates/ffi` 的 UniFFI 绑定调用）。使用说明见 `dist/安卓说明.md`，设计见 `docs/superpowers/specs/2026-11-12-review-monitor-android-design.md`。

```bash
bash android/build-rust.sh              # 编译 Rust 库（需要 Android NDK 和 cargo-ndk）并生成 Kotlin 绑定
cd android && ./gradlew assembleRelease # 产物：android/app/build/outputs/apk/release/app-release.apk
```

登录在应用自己的登录页完成；美团的滑块验证需要你自己拖，程序不会代做。

## 运行（Windows）

```powershell
cargo run -p review-monitor            # 调试版，带控制台日志
cargo build --release -p review-monitor # 发布版：target\release\review-monitor.exe
```

需要 Windows 10/11 和 WebView2 运行时（Win11 自带；Win10 一般随 Edge 装好了）。同一时间只能开一个实例，再开会提示已在运行。

## 第一次使用

1. 打开程序，点左侧「后台页面」。
2. 在里面登录经营宝账号。**滑块请手动拖**，程序不会自动填表或拖滑块。
3. 登录后左下角显示「后台已登录」，几秒后开始第一轮检查。
4. 第一轮只记录已有的评价、不提醒（想让已有差评也提醒，在设置里打开「首次运行也提醒已有差评」）。之后出现的新差评才会弹通知。

登录状态保存在本机，重启程序不用重新登录。如果后台掉线，程序会暂停检查、弹一次通知并切到「后台页面」，重新登录后自动补拉掉线期间的评价。

关掉窗口不会退出，程序缩到托盘继续监控。真正退出：托盘图标右键 →「退出」。

## 点通知跳转

- 点「新差评」通知：打开主窗口 → 后台页面 → 自动切到美团/点评标签，滚到那条评价并黄框高亮，同时标为已读。差评列表里点卡片效果一样。
- 点「需要登录」通知：打开后台页面去登录。
- 程序退出后，从操作中心点旧通知也行：会先启动程序再跳过去。
- 原理：通知里带一个 `review-monitor://open?review=dp:<id>` 链接。程序每次启动时在 `HKCU\Software\Classes\review-monitor` 注册这个协议（指向当前 exe），在 `HKCU\Software\Classes\AppUserModelId\ReviewMonitor.App` 注册通知显示名和图标。只写当前用户，不需要管理员权限。点通知时系统再启动一个 exe，它发现已有实例在跑，就把链接写进 `%APPDATA%\review-monitor\activate.txt` 交给那个实例，然后自己退出。
- 这个链接任何网页都能触发，所以解析很严格：只认「打开」「后台页」「定位某条评价（平台 + 纯数字 id）」三种，别的一律当作「打开窗口」。
- 再双击一次 exe 也一样：会把已经在运行的窗口提到最前面，不会开第二份。
- 不用了想清干净：删掉上面两个注册表项即可。

## 数据目录

全部在 `%APPDATA%\review-monitor\`：

| 路径 | 内容 |
|---|---|
| `config.toml` | 配置（设置页改的就是它） |
| `config.toml.bad` | 配置文件损坏时的备份，程序会改用默认值并在顶部提示 |
| `data.db` | SQLite：评价、推送发件箱、运行状态、登录 cookie（用 Windows 的 DPAPI 加密，只有当前用户能解开）；另有系统消息发件箱、加密保存的企业微信机器人地址和微信公众号 appsecret |
| `webview\` | 内嵌浏览器的数据（网页的登录状态） |
| `logs\` | 按天滚动的日志，保留 14 天 |

想退出登录：先退出程序，再把 `webview\` 和 `data.db` 都删掉（两边各存了一份登录状态）。删掉 `data.db` 会清空评价记录，重新做一次「首次运行」。

## 配置

设置页里都能改，保存时会校验。对应 `config.toml`：

```toml
[poll]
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

[notify.wecom]                  # 企业微信群提醒（只有 Windows 版）；机器人地址不在这里，加密存在 data.db
enabled = false
mention_mobiles = ["13800000000"]   # 要 @ 的人的手机号；写 "所有人" 就是 @所有人
template = "【新差评】{平台} {星级}★\n门店：{门店}\n时间：{时间}\n内容：{内容}"

[notify.wechat_mp]              # 微信公众号测试号模板消息（只有 Windows 版）；appsecret 不在这里，加密存在 data.db
enabled = false
app_id = "wx0123456789abcdef"   # 测试号的 appID：wx 开头的 18 位字母数字
template_id = ""                # 测试号「模板消息接口」里新增的模板的 ID
open_ids = []                   # 接收人 openid，测试号页面用户列表里复制；开启时至少一个
```

推送失败会按 1、5、15、15 分钟重试，第 5 次仍失败就放弃并在界面顶部提示。掉线、恢复、接口连续失败这些系统消息也按同样规则重试，企业微信里不 @ 人。微信公众号要发给多人时，有人没收到整条就算失败、按同样规则重试，重试时跳过已经收到的人（只记在内存里，程序重启后最坏多发一遍）。接口连续失败 3 次会提醒一次，同类提醒 6 小时内不重复。

## 代码结构

```
crates/core/       rm-core：纯 Rust 核心，只有领域类型、端口、用例和内存实现
                   （依赖只有 thiserror、chrono、rand、tracing；不碰网络、数据库、操作系统）
  tests/architecture.rs  架构测试：核心源码不许出现 ureq、rusqlite、windows、serde、toml 等外部 crate
  src/reviews/       平台、评价、去重键、差评判定（rules.rs）、星级、查询时间窗
  src/monitoring/    轮询用例 Poller、调度（间隔、抖动、退避）、登录状态、凭据；
                     端口：评价来源 ReviewSource、评价存储 ReviewStore、密钥保管 SecretStore，各带内存实现；
                     review_store_contract.rs 是评价存储的契约测试，内存和 SQLite 两个实现各跑一遍
  src/browsing/      评价页：筛选项、星级细筛、回复字数规则；端口 MerchantConsole（目前只有安卓版有评价页）
  src/notify/        提醒 Alert、推送渠道端口 Notifier、发件箱分发 Dispatcher、企业微信的消息模板和机器人地址、
                     微信公众号的模板字段（wechat_mp_message.rs）和 appsecret
  src/config.rs      配置类型和校验；config_store.rs 是配置端口 ConfigStore
  src/activation.rs  点通知跳转的 review-monitor:// 链接
crates/adapters/   rm-adapters：端口的实现，外部依赖全在这里
  src/meituan/       经营宝接口（ureq 直连，Windows、安卓共用）：拼请求、解析 JSON、判断掉线；
                     MeituanClient 同时是评价来源和评价页
  src/sqlite_review_store.rs     SQLite：评价去重、发件箱、系统消息发件箱、运行状态
  src/sqlite_secret_store.rs     登录 cookie、企业微信机器人地址、微信公众号 appsecret 存进 data.db（Windows 用 dpapi.rs 加密）
  src/toml_config_store.rs       config.toml 的读写
  src/windows_toast_notifier.rs  Windows 系统通知
  src/wecom_notifier.rs          企业微信群机器人
  src/wechat_mp_notifier.rs      微信公众号测试号模板消息（换 access_token、逐人发送、发到一半时记住进度）
crates/app/        Windows 组合根：main.rs 把端口和实现接起来；Slint 界面 + wry 内嵌 WebView + 托盘
  channels.rs  按配置造推送渠道（build_dispatcher）
  webview.rs   WebView 只管登录界面和定位评价
  harvest.rs   什么时候把网页里的登录 cookie 交给 poller
crates/ffi/        安卓组合根：Engine 接线，UniFFI 门面
android/           安卓版界面、前台服务、登录网页
web/reveal.js      Windows：注入后台页面，上报页面导航、定位评价
web/login.js       安卓：注入登录页，代填账号密码和短信验证码
```

依赖只向内指：`app`、`ffi` → `adapters` → `core`。分层遵循 rust-style-kit 的 rust-hexagonal skill。

测试：`cargo test --workspace`；只跑架构测试：`cargo test -p rm-core --test architecture`。

## 新增推送渠道（手机通知、短信等）

1. 在 `crates/adapters/src/` 里新建文件（如 `sms_notifier.rs`），实现核心的 `Notifier` 端口，并在 `lib.rs` 里 `pub use`：

   ```rust
   use rm_core::notify::{Alert, Notifier, NotifyError};

   pub struct SmsNotifier { /* 配置 */ }
   impl Notifier for SmsNotifier {
       fn id(&self) -> &'static str { "sms" }
       fn send(&self, alert: &Alert) -> Result<(), NotifyError> {
           // alert.title / alert.body / alert.kind / alert.platform / alert.star
           // 对方拒收：NotifyError::Rejected { reason }；发不出去：NotifyError::Unreachable { reason }
           Ok(())
       }
   }
   ```

   `send` 返回 `Err` 时发件箱会自动重试，不用自己写重试。

2. 在组合根登记：Windows 在 `crates/app/src/channels.rs` 的 `build_dispatcher` 里加一个分支 `"sms" => notifiers.push(Box::new(SmsNotifier { .. }))`；安卓在 `crates/ffi/src/lib.rs` 的 `build_dispatcher`。
3. 要写进 `notify.enabled` 的渠道，才在 `crates/core/src/config.rs` 的 `KNOWN_NOTIFIERS` 里加上 `"sms"`。旧版读到不认识的渠道 id 会把整份配置退回默认值，所以像企业微信这样自带开关的渠道不进 `notify.enabled`，开关和配置放在自己的 `[notify.xxx]` 段（核心 `config.rs` 加类型和校验，`crates/adapters/src/toml_config_store.rs` 加带 `#[serde(default)]` 的段，老配置文件才读得进来）。账号密码、地址这类要保密的，走 `SecretStore` 加密存，不写进 config.toml。
4. 设置页（`crates/app/ui/settings.slint` 的「推送渠道」一节，和 `main.rs` 里的 `settings_to_ui` / `settings_from_ui`）加一个开关。

新差评会给每个启用的渠道各建一条发件箱记录，一个渠道失败不影响其他渠道。

## 不做的事

- 不自动回复，不调用申诉等其他写接口。唯一的写操作是安卓评价页里你亲手确认发送的回复。
- 不自动登录、不拖滑块、不读取你平时用的浏览器里的 Cookie（只用程序自己内嵌浏览器里的）。
- 只看登录账号名下的门店。

## 许可

MIT，见 `LICENSE`。本项目与美团、大众点评没有关联；请只用于你自己有权访问的门店后台，并遵守平台的服务协议。
