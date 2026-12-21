pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("the application window must open");
}
