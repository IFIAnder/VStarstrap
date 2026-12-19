// A different Tauri identifier means a different config, client cache and
// WebView profile. Never let a test build replace the normal launcher binary.
fn guard_profile() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    let Ok(overrides) = std::env::var("TAURI_CONFIG") else {
        return;
    };
    let patch: serde_json::Value = serde_json::from_str(&overrides).expect("invalid TAURI_CONFIG");
    let Some(id) = patch.get("identifier") else {
        return;
    };
    let base: serde_json::Value = serde_json::from_str(include_str!("tauri.conf.json")).unwrap();
    let standard =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("target");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    if id != &base["identifier"]
        && (out.starts_with(&standard) || std::env::var_os("CARGO_TARGET_DIR").is_none())
    {
        panic!("A different VStarstrap identifier requires a separate CARGO_TARGET_DIR outside src-tauri/target");
    }
}

fn main() {
    guard_profile();
    let windows =
        tauri_build::WindowsAttributes::new().app_manifest(include_str!("windows.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to generate Tauri resources");

    // New MinGW-w64 runtimes supply a second RT_MANIFEST (ID 1) via GCC's
    // endfile specs. Keep the combined application manifest, not that fallback.
    if std::env::var("TARGET").unwrap().ends_with("-windows-gnu") {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rerun-if-changed=mingw-resources.ld");
        println!("cargo:rustc-link-arg-bin=vstarstrap=-T{root}/mingw-resources.ld");
    }
}
