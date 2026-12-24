//! Notes whether this is the code of a release, and gives CUE.exe its icon and
//! the details Windows shows in Properties.
use std::path::Path;
use std::process::Command;

/// Everything that ends up in the app.
const APP: [&str; 6] = ["src", "assets", "licences", "Cargo.toml", "Cargo.lock", "build.rs"];

fn main() {
    for p in APP {
        println!("cargo:rerun-if-changed={p}");
    }
    println!("cargo:rerun-if-env-changed=CUE_RELEASE");
    if unreleased() {
        println!("cargo:rustc-env=CUE_UNRELEASED=1");
    }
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

/// Whether the app differs from the release with this version number.
fn unreleased() -> bool {
    // The release script builds a version just before it gets its tag.
    // Without Git nothing can be compared, as in a source zip from GitHub.
    if std::env::var_os("CUE_RELEASE").is_some() || !Path::new(".git").exists() {
        return false;
    }
    // These change with every commit, pull and new tag.
    for p in [".git/logs/HEAD", ".git/refs/tags", ".git/packed-refs"] {
        if Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    let tag = format!("refs/tags/v{}", env!("CARGO_PKG_VERSION"));
    let same = Command::new("git").args(["diff", "--quiet", &tag, "--"]).args(APP).status();
    same.is_ok_and(|s| !s.success())
}
