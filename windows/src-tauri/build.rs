fn main() {
    // Note: the `ui/` assets are embedded by `tauri::generate_context!` at macro expansion
    // time, so editing only ui/*.html|css|js does not make Cargo rebuild this crate. Touch a
    // Rust source file (or run `cargo clean -p tapsay`) after changing the frontend.
    println!("cargo:rerun-if-changed=../ui");
    println!("cargo:rerun-if-changed=icons");

    // Use asInvoker for both debug and release builds so TapSay works on restricted PCs
    // without UAC by default. Users who want elevation can enable "Run as administrator
    // by default" in Settings (auto-elevates on startup via ShellExecuteW "runas").
    let manifest = include_str!("app-asInvoker.manifest");
    let windows = tauri_build::WindowsAttributes::new().app_manifest(manifest);
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri-build");
}
