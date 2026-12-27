//! The tests for Windows run in the encoding that the manifest of Sweep asks for. Without this they would not notice what
//! goes wrong only in the finished program: 2.0.0 read `C:\\Проект` in a shortcut as a folder that does not exist.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=tests/tests.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo says where the crate is");
        println!("cargo::rustc-link-arg-tests=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-tests=/MANIFESTINPUT:{folder}\\tests\\tests.manifest");
    }
}
