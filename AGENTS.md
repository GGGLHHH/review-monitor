# review-monitor

美团 / 大众点评差评监控：Windows 版（`crates/app`）和安卓版（`android/`）共用 `crates/core` 的业务逻辑。总览见 `README.md`。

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
cargo ndk -t arm64-v8a clippy -p rm-ffi -p rm-core --all-targets -- -D warnings
```

改了 `crates/ffi` 导出的接口，要跑 `android/build-rust.sh` 重新生成 Kotlin 绑定，再 `cd android && ./gradlew assembleDebug`。

### 例外

- `crates/app/src/main.rs` 的 `mod ui`：Slint 由 `ui/*.slint` 生成的代码，放开 `absolute_paths`、`unwrap_used`、`todo`。
  依据：生成的代码不归本项目改（本项目的取舍）。