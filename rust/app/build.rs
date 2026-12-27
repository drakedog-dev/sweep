fn main() {
    let ui = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/main.slint", ui).expect("the interface does not compile");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../app/sweep.ico").set("ProductName", "Sweep").set("FileDescription", "Sweep");
        res.set_manifest_file("sweep.manifest");
        res.compile().expect("the icon and the manifest cannot be put into the program");
    }
}
