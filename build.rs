//! Gives CUE.exe its icon and the details Windows shows in Properties.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon/icon.ico")
            .set("ProductName", "CUE")
            .set("FileDescription", "CUE (Captioning Utility Engine)")
            .set("LegalCopyright", "Copyright (C) 2026 Zachary Xu. GNU GPL, version 3 or later.")
            .set("OriginalFilename", "CUE.exe");
        r.compile().expect("the icon could not be added");
    }
}
