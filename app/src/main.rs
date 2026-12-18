//! MacWin app — Tauri v2 host: settings window, tray, engine bridge.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod record;

use base64::Engine as _;
use macwin_engine::{CaptureEvent, CaptureMode, Config, Engine, EngineEvent, Status};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};

struct AppState {
    engine: Option<Engine>,
    path: PathBuf,
    /// Config warnings / engine start errors, shown in the UI.
    notices: Mutex<Vec<String>>,
    tray_toggle: CheckMenuItem<Wry>,
    /// Captures waiting in an annotate window: id → (temp png, final path).
    pending: Mutex<HashMap<u32, (PathBuf, PathBuf)>>,
}

static NEXT_ANNOTATE: AtomicU32 = AtomicU32::new(1);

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

/// Screenshot from the UI: hide our window first so it is not in the shot.
#[tauri::command]
fn capture(app: AppHandle, state: tauri::State<AppState>, mode: CaptureMode, clipboard_only: bool) -> Result<(), String> {
    let engine = state.engine()?;
    let mut delay = 0;
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            delay = 350;
        }
    }
    if let Some(w) = app.get_webview_window("capturebar") {
        let _ = w.close();
        delay = delay.max(300);
    }
    engine.capture(mode, clipboard_only, delay);
    Ok(())
}

fn pending(state: &AppState, id: u32) -> Result<(PathBuf, PathBuf), String> {
    state.pending.lock().unwrap().get(&id).cloned().ok_or_else(|| "這張截圖已處理".to_string())
}

fn decode_data_url(data_url: &str) -> Result<Vec<u8>, String> {
    let b64 = data_url.split_once(",").map(|x| x.1).unwrap_or(data_url);
    base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())
}

/// The capture being annotated, as a data URL, plus its target file name.
#[tauri::command]
fn annotate_image(state: tauri::State<AppState>, id: u32) -> Result<(String, String), String> {
    let (temp, target) = pending(&state, id)?;
    let bytes = std::fs::read(&temp).map_err(|e| e.to_string())?;
    let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok((format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)), name))
}

/// Save the annotated PNG to the capture's target path. Returns that path.
#[tauri::command]
fn annotate_save(state: tauri::State<AppState>, id: u32, data_url: String) -> Result<String, String> {
    let (temp, target) = pending(&state, id)?;
    let copy = state.engine()?.config().screenshot.copy_clipboard;
    macwin_engine::save_png(&decode_data_url(&data_url)?, &target, copy)?;
    state.pending.lock().unwrap().remove(&id);
    let _ = std::fs::remove_file(temp);
    Ok(target.display().to_string())
}

#[tauri::command]
fn annotate_copy(data_url: String) -> Result<(), String> {
    macwin_engine::copy_png(&decode_data_url(&data_url)?)
}

/// Throw the capture away (nothing is saved).
#[tauri::command]
fn annotate_discard(state: tauri::State<AppState>, id: u32) {
    if let Some((temp, _)) = state.pending.lock().unwrap().remove(&id) {
        let _ = std::fs::remove_file(temp);
    }
}

/// An annotate window closed without Save/Discard: keep the original, like macOS.
fn finish_annotate_window(app: &AppHandle, label: &str) {
    let Some(id) = label.strip_prefix("annotate-").and_then(|s| s.parse::<u32>().ok()) else { return };
    let st = app.state::<AppState>();
    let entry = st.pending.lock().unwrap().remove(&id);
    if let Some((temp, target)) = entry {
        if std::fs::rename(&temp, &target).is_err()
            && std::fs::copy(&temp, &target).is_ok() {
                let _ = std::fs::remove_file(&temp);
            }
        let _ = app.emit("engine-event", EngineEvent::Capture(CaptureEvent::Saved { path: target.display().to_string() }));
    }
}

fn open_annotator(app: &AppHandle, temp: &str, target: &str) {
    let id = NEXT_ANNOTATE.fetch_add(1, Ordering::Relaxed);
    if let Some(st) = app.try_state::<AppState>() {
        st.pending.lock().unwrap().insert(id, (PathBuf::from(temp), PathBuf::from(target)));
    }
    let built = WebviewWindowBuilder::new(app, format!("annotate-{id}"), WebviewUrl::App(format!("index.html#annotate={id}").into()))
        .title("標註截圖 — MacWin")
        .inner_size(1100.0, 760.0)
        .min_inner_size(640.0, 420.0)
        .center()
        .focused(true)
        .build();
    if built.is_err() {
        finish_annotate_window(app, &format!("annotate-{id}"));
    }
}

#[tauri::command]
async fn capture_bar(app: AppHandle) {
    record::capture_bar(&app);
}

#[tauri::command]
fn record_start(app: AppHandle, region: bool) -> Result<(), String> {
    record::start(&app, region)
}

#[tauri::command]
fn record_stop(app: AppHandle) {
    record::stop(&app);
}

#[tauri::command]
fn record_status(app: AppHandle) -> Option<record::RecStatus> {
    record::status(&app)
}

#[tauri::command]
fn set_recorder(app: AppHandle, recorder: macwin_engine::RecordingConfig) -> Result<(), String> {
    record::set_config(&app, recorder)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn on_engine_event(app: &AppHandle, ev: EngineEvent) {
    if let EngineEvent::CaptureBar = ev {
        let app = app.clone();
        let a2 = app.clone();
        // Windows must be created off the hook/worker threads' critical path.
        let _ = app.run_on_main_thread(move || record::capture_bar(&a2));
        return;
    }
    if let EngineEvent::Capture(CaptureEvent::Annotate { temp, target }) = &ev {
        open_annotator(app, temp, target);
        return;
    }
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
            let shot_full = MenuItem::with_id(app, "shot_full", "擷取全螢幕（⌘⇧3）", true, None::<&str>)?;
            let shot_region = MenuItem::with_id(app, "shot_region", "框選截圖（⌘⇧4）", true, None::<&str>)?;
            let rec_item = MenuItem::with_id(app, "record", "螢幕錄影…（⌘⇧5）", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&toggle, &sep, &shot_full, &shot_region, &rec_item, &sep2, &open, &edit, &quit])?;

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
            app.manage(AppState { engine, path, notices: Mutex::new(notices), tray_toggle: toggle, pending: Mutex::new(HashMap::new()) });
            app.manage(record::RecState::new(rec_item));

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
                        "shot_full" | "shot_region" => {
                            if let Some(e) = &st.engine {
                                let mode = if event.id.as_ref() == "shot_full" { CaptureMode::Fullscreen } else { CaptureMode::Region };
                                // Let the tray menu close before the screen is grabbed.
                                e.capture(mode, false, 250);
                            }
                        }
                        "record" => record::capture_bar(app),
                        "quit" => {
                            record::stop(app);
                            app.exit(0)
                        }
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle();
                        if app.state::<record::RecState>().is_recording() {
                            record::stop(app);
                        } else {
                            show_main(app);
                        }
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                // Closing the settings window keeps MacWin running in the tray.
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let _ = window.hide();
                    api.prevent_close();
                }
            } else if window.label().starts_with("annotate-") && matches!(event, WindowEvent::Destroyed) {
                finish_annotate_window(window.app_handle(), window.label());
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
            open_config_file,
            capture,
            annotate_image,
            annotate_save,
            annotate_copy,
            annotate_discard,
            capture_bar,
            record_start,
            record_stop,
            record_status,
            set_recorder
        ])
        .run(tauri::generate_context!())
        .expect("error while running MacWin");
}
