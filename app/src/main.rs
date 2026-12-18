//! MacWin app — Tauri v2 host: settings window, tray, engine bridge.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use macwin_engine::{Config, Engine, EngineEvent, Status};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent, Wry};

struct AppState {
    engine: Option<Engine>,
    path: PathBuf,
    /// Config warnings / engine start errors, shown in the UI.
    notices: Mutex<Vec<String>>,
    tray_toggle: CheckMenuItem<Wry>,
}

impl AppState {
    fn engine(&self) -> Result<&Engine, String> {
        self.engine.as_ref().ok_or_else(|| "鍵盤引擎未啟動".to_string())
    }
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Result<Config, String> {
    Ok(state.engine()?.config())
}

/// Apply + persist. Returns warnings for entries that were skipped.
#[tauri::command]
fn save_config(state: tauri::State<AppState>, config: Config) -> Result<Vec<String>, String> {
    let engine = state.engine()?;
    let warnings = engine.set_config(config);
    engine.config().save(&state.path)?;
    Ok(warnings)
}

/// Re-read the TOML file (after editing it by hand).
#[tauri::command]
fn reload_config(state: tauri::State<AppState>) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(&state.path).map_err(|e| e.to_string())?;
    let config = Config::parse(&text)?;
    Ok(state.engine()?.set_config(config))
}

#[tauri::command]
fn get_status(state: tauri::State<AppState>) -> Result<Status, String> {
    Ok(state.engine()?.status())
}

#[tauri::command]
fn take_notices(state: tauri::State<AppState>) -> Vec<String> {
    std::mem::take(&mut *state.notices.lock().unwrap())
}

#[tauri::command]
fn set_enabled(state: tauri::State<AppState>, on: bool) -> Result<(), String> {
    state.engine()?.set_enabled(on);
    Ok(())
}

#[tauri::command]
fn test_osd(state: tauri::State<AppState>, text: String) -> Result<(), String> {
    state.engine()?.show_osd(text);
    Ok(())
}

#[tauri::command]
fn config_path(state: tauri::State<AppState>) -> String {
    state.path.display().to_string()
}

#[tauri::command]
fn open_config_file(state: tauri::State<AppState>) -> Result<(), String> {
    std::process::Command::new("notepad.exe")
        .arg(&state.path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn on_engine_event(app: &AppHandle, ev: EngineEvent) {
    if let EngineEvent::Enabled(on) = ev {
        if let Some(st) = app.try_state::<AppState>() {
            let _ = st.tray_toggle.set_checked(on);
            if let Some(engine) = &st.engine {
                let _ = engine.config().save(&st.path);
            }
        }
    }
    let _ = app.emit("engine-event", ev);
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .setup(|app| {
            let path = Config::default_path();
            let (config, load_err) = Config::load_or_create(&path);
            let mut notices: Vec<String> = load_err.into_iter().collect();
            let enabled = config.engine.enabled;

            let toggle = CheckMenuItem::with_id(app, "toggle", "啟用 Mac 鍵位（Ctrl+Alt+M）", true, enabled, None::<&str>)?;
            let open = MenuItem::with_id(app, "open", "開啟設定…", true, None::<&str>)?;
            let edit = MenuItem::with_id(app, "edit", "編輯設定檔（TOML）", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "結束 MacWin", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&toggle, &open, &edit, &sep, &quit])?;

            let handle = app.handle().clone();
            let engine = match Engine::start(config, Box::new(move |ev| on_engine_event(&handle, ev))) {
                Ok((engine, warnings)) => {
                    notices.extend(warnings);
                    Some(engine)
                }
                Err(e) => {
                    notices.push(format!("鍵盤引擎啟動失敗：{e}"));
                    None
                }
            };
            app.manage(AppState { engine, path, notices: Mutex::new(notices), tray_toggle: toggle });

            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("icon"))
                .tooltip("MacWin")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    let st = app.state::<AppState>();
                    match event.id.as_ref() {
                        "toggle" => {
                            if let Some(e) = &st.engine {
                                e.set_enabled(!e.enabled());
                            }
                        }
                        "open" => show_main(app),
                        "edit" => {
                            let _ = std::process::Command::new("notepad.exe").arg(&st.path).spawn();
                        }
                        "quit" => app.exit(0),
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps MacWin running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_version,
            get_config,
            save_config,
            reload_config,
            get_status,
            take_notices,
            set_enabled,
            test_osd,
            config_path,
            open_config_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running MacWin");
}
