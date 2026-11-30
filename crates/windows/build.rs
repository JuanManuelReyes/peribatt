// Embeds peribatt.exe.manifest (Windows 10/11 compatibility + per-monitor DPI awareness).
// Only for Windows targets built with the MSVC linker; other targets get a stub binary.
fn main() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("peribatt.exe.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
