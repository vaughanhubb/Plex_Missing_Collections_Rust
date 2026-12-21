pub mod config;
pub mod http;
pub mod models;
pub mod plex;
pub mod scanner;
pub mod secret;
pub mod tmdb;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("the application window must open");
}
