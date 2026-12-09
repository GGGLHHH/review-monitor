use std::env;
use std::fs;
use std::path::Path;

fn main() {
    // 微信公众号 appsecret：从不进库的 secrets/wechat-mp.secret 读，编译期注入、不写进源码。
    // 没有这个文件就用占位值（32 位 0，格式合法但不是真 secret）：无凭据也能编译/跑 CI。
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR 没设置");
    let secret_file = Path::new(&manifest_dir).join("secrets/wechat-mp.secret");
    println!("cargo:rerun-if-changed={}", secret_file.display());
    let secret = fs::read_to_string(&secret_file)
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let secret = if secret.is_empty() {
        "0".repeat(32)
    } else {
        secret
    };
    println!("cargo:rustc-env=RM_WECHAT_MP_SECRET={secret}");

    // 内置控件（输入框、滚动条、列表）用深色风格，和自定义的深色主题一致
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("slint 编译失败");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("FileDescription", "差评监控");
        resource.set("ProductName", "差评监控");
        resource.compile().expect("资源编译失败");
    }
}
