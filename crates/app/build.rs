use std::env;

fn main() {
    slint_build::compile("ui/app.slint").expect("slint 编译失败");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("FileDescription", "差评监控");
        resource.set("ProductName", "差评监控");
        resource.compile().expect("资源编译失败");
    }
}
