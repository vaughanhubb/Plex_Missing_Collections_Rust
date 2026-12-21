mod commands;
pub mod config;
mod error;
pub mod http;
pub mod models;
pub mod plex;
mod poster;
pub mod scanner;
pub mod secret;
mod session;
pub mod tmdb;

use std::sync::Arc;

use tauri::Manager;

use crate::config::Config;
use crate::session::Session;

pub fn run() {
    tauri::Builder::default()
        .manage(Session::default())
        .setup(|app| {
            let dir = app.path().local_data_dir()?.join("PlexMissingCollections");
            let config: commands::ConfigState = Config::open(dir).ok().map(Arc::new);
            app.manage(config);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::start_scan,
            commands::cancel_scan,
            commands::open_tmdb,
        ])
        .register_asynchronous_uri_scheme_protocol("poster", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let session = app.state::<Session>();
                responder.respond(poster::respond(&session, request.uri().path()).await);
            });
        })
        .run(tauri::generate_context!())
        .expect("the application window must open");
}
