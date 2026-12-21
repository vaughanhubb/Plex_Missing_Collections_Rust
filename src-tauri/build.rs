fn main() {
    // Tauri permits every registered command unless the commands are listed here.
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "get_settings",
            "save_settings",
            "start_scan",
            "cancel_scan",
            "open_tmdb",
        ]));
    tauri_build::try_build(attributes).expect("the Tauri configuration must be valid");
}
