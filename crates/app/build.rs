use std::env;

fn main() {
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
