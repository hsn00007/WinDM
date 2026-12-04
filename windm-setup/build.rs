// Embeds the real WinDM installer (path in WINDM_INSTALLER, made by `tauri build`) and WinDM's icon.
use std::path::PathBuf;

fn main() {
    // The Visual C++ runtime goes inside the exe: a clean PC has no VCRUNTIME140.dll (Sandbox test, 2026-12-01).
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-env-changed=WINDM_INSTALLER");
    println!("cargo:rerun-if-changed=../windm/src-tauri/icons/icon.ico");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("installer.bin");
    match std::env::var("WINDM_INSTALLER") {
        Ok(p) if !p.is_empty() => {
            println!("cargo:rerun-if-changed={p}");
            std::fs::copy(&p, &out).expect("WINDM_INSTALLER: can't read the installer");
        }
        _ => std::fs::write(&out, b"").unwrap(),
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The icon and the file's name and version (Properties › Details), written from this crate's version: code
        // signing (SignPath) requires every signed file to carry its product name and version.
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap().replace('\\', "/");
        let v = std::env::var("CARGO_PKG_VERSION").unwrap();
        let n: Vec<u32> = v.split(['.', '-']).take(3).map(|x| x.parse().unwrap_or(0)).collect();
        let (a, b, c) = (n[0], n.get(1).copied().unwrap_or(0), n.get(2).copied().unwrap_or(0));
        let rc = format!(
            r#"1 ICON "{dir}/../windm/src-tauri/icons/icon.ico"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "WinDM"
      VALUE "FileDescription", "WinDM Setup"
      VALUE "FileVersion", "{v}"
      VALUE "InternalName", "WinDM-Setup"
      VALUE "LegalCopyright", "MIT licence"
      VALUE "OriginalFilename", "WinDM-Setup.exe"
      VALUE "ProductName", "WinDM"
      VALUE "ProductVersion", "{v}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
        );
        let rc_path = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("setup.rc");
        std::fs::write(&rc_path, rc).unwrap();
        embed_resource::compile(&rc_path, embed_resource::NONE).manifest_optional().unwrap();
    }
}
