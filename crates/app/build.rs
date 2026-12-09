use std::env;

fn main() {
    slint_build::compile("ui/app.slint").expect("slint 编译失败");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "差评监控");
        res.set("ProductName", "差评监控");
        res.compile().expect("资源编译失败");
    }
}
