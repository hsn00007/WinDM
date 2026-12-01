// Embeds the real WinDM installer (path in WINDM_INSTALLER, made by `tauri build`) and WinDM's icon.
use std::path::PathBuf;

fn main() {
    // The Visual C++ runtime goes inside the exe: a clean PC has no VCRUNTIME140.dll (Sandbox test, 2026-12-01).
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-env-changed=WINDM_INSTALLER");
    println!("cargo:rerun-if-changed=setup.rc");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("installer.bin");
    match std::env::var("WINDM_INSTALLER") {
        Ok(p) if !p.is_empty() => {
            println!("cargo:rerun-if-changed={p}");
            std::fs::copy(&p, &out).expect("WINDM_INSTALLER: can't read the installer");
        }
        _ => std::fs::write(&out, b"").unwrap(),
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("setup.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
