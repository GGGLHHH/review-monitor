# review-monitor

美团 / 大众点评差评监控。总览见 `README.md`。代码分三层，依赖只向内指：

- `crates/core`（rm-core）：纯 Rust 核心——领域类型、端口、用例、内存实现。依赖只有 thiserror、chrono、rand、tracing。
- `crates/adapters`（rm-adapters）：端口的实现，外部依赖都在这里（经营宝 HTTP、SQLite、toml、DPAPI、Windows 通知、企业微信、微信公众号）。
- `crates/app`（Windows 版）/ `crates/ffi`（安卓版 `android/` 的 UniFFI 门面）：组合根，启动时把端口接到实现上。

## 架构

遵循 rust-hexagonal skill（同在 rust-style-kit 里），交付前按它的清单逐条过。`crates/core/tests/architecture.rs` 守分层：核心源码点名外部 crate 就失败（`cargo test -p rm-core --test architecture`）。

## 代码风格

遵循 Google Rust 风格指南，写法和判断标准见 rust-style skill（https://github.com/GGGLHHH/rust-style-kit）。本项目是应用。
lint 配置由 rust-style-kit 生成，标记里的内容不手改；升级时重跑它的 `apply.sh .`。每个改动过：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

`#[cfg(target_os = "android")]` 的代码在 Windows 上不参与检查，要再跑一遍安卓目标的 clippy（需要 Android NDK）：

```bash
cargo ndk -t arm64-v8a clippy -p rm-ffi -p rm-core -p rm-adapters --all-targets -- -D warnings
```

改了 `crates/ffi` 导出的接口，要跑 `android/build-rust.sh` 重新生成 Kotlin 绑定，再 `cd android && ./gradlew assembleDebug`。

### 例外

- `crates/app/src/main.rs` 的 `mod ui`：Slint 由 `ui/*.slint` 生成的代码，放开 `absolute_paths`、`unwrap_used`、`todo`。
  依据：生成的代码不归本项目改（本项目的取舍）。
- `ConfigStore`、`MerchantConsole` 没有内存实现（rust-hexagonal「内存实现」一行）。
  依据：配置只在组合根读写一次，评价页的查询没有核心用例要测；写了没人用（本项目的取舍）。
- 契约测试模块 `review_store_contract` 靠 feature `contract-tests` 对适配器 crate 公开，不在 `cfg(test)` 里（rust-hexagonal「契约测试」一行）。
  依据：SQLite 实现在另一个 crate，只能这样调到同一组函数（本项目的取舍）。