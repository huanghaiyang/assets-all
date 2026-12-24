//! Embeds the PolyForge brand icon (and basic version metadata) into Windows
//! executables via a compiled `.rc` resource. On other platforms this is a no-op.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico");
    res.set("ProductName", "PolyForge");
    res.set("FileDescription", "PolyForge — PBR 贴图与 3D 资产工坊");
    res.set("CompanyName", "PolyForge");
    res.set("LegalCopyright", "Copyright (c) PolyForge contributors · MIT License");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows icon resource: {err}");
    }
}