fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../site/assets/zipwiz.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winresource::WindowsResource::new()
        .set_icon("../../site/assets/zipwiz.ico")
        .set("CompanyName", "BatchRouter")
        .set("ProductName", "ZipWiz")
        .set("FileDescription", "ZipWiz")
        .compile()
        .expect("compile ZipWiz Windows resources");
}
