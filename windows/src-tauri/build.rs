fn main() {
    // Note: the `ui/` assets are embedded by `tauri::generate_context!` at macro expansion
    // time, so editing only ui/*.html|css|js does not make Cargo rebuild this crate. Touch a
    // Rust source file (or run `cargo clean -p tapsay`) after changing the frontend.
    println!("cargo:rerun-if-changed=../ui");
    println!("cargo:rerun-if-changed=icons");

    // Release builds declare `requireAdministrator` in their manifest so TapSay can type
    // into elevated windows (and create its own "run at logon, highest privileges" task).
    // Debug builds keep the same DPI setup but stay asInvoker, so the app can be started
    // from a normal shell while developing.
    let manifest = if std::env::var("PROFILE").as_deref() == Ok("release") {
        include_str!("app.manifest")
    } else {
        include_str!("app-asInvoker.manifest")
    };
    let windows = tauri_build::WindowsAttributes::new().app_manifest(manifest);
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri-build");
}
