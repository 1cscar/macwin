//! MacWin app — Tauri v2 host: window, tray, settings bridge.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use macwin_engine::EngineConfig;

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn engine_config() -> EngineConfig {
    EngineConfig::default()
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_version, engine_config])
        .run(tauri::generate_context!())
        .expect("error while running MacWin");
}