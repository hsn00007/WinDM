// Builds the Visual C++ runtime into the helper (like Tauri does for windm.exe): a clean PC has no
// VCRUNTIME140.dll, and Edge / Chrome couldn't start the helper there (Sandbox test, 2026-12-01).
fn main() {
    static_vcruntime::metabuild();
}
