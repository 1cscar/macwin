//! Screen recording control: Cmd+Shift+5 toolbar, start/stop, the floating
//! stop pill and the tray item.

use crate::AppState;
use macwin_engine::RecordingConfig;
use macwin_recorder::{clicks::Clicks, output_path, Recording, Target};
use serde::Serialize;
use std::sync::Mutex;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

pub struct RecState {
    current: Mutex<Option<(Recording, Option<Clicks>)>>,
    /// Starting (region selection / encoder setup) in progress.
    busy: Mutex<bool>,
    pub tray_item: MenuItem<Wry>,
}

impl RecState {
    pub fn new(tray_item: MenuItem<Wry>) -> Self {
        Self { current: Mutex::new(None), busy: Mutex::new(false), tray_item }
    }
    pub fn is_recording(&self) -> bool {
        self.current.lock().unwrap().is_some()
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RecEvent {
    Started { path: String, width: u32, height: u32, hardware: bool, warnings: Vec<String> },
    Saved { path: String },
    Failed { error: String },
}

#[derive(Serialize)]
pub struct RecStatus {
    pub elapsed_ms: u64,
    pub path: String,
}

/// Keep our own windows out of the recording / screenshots.
fn exclude_from_capture(w: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY};
    if let Ok(h) = w.hwnd() {
        unsafe {
            let _ = SetWindowDisplayAffinity(HWND(h.0 as _), WINDOW_DISPLAY_AFFINITY(0x11));
        }
    }
}

/// Logical position for a window of `size` centred horizontally on the monitor
/// under the cursor, `from_top`/`from_bottom` logical px from the edge.
fn place(app: &AppHandle, w: f64, h: f64, top: Option<f64>, bottom: Option<f64>) -> (f64, f64) {
    let mon = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = mon else { return (200.0, 200.0) };
    let s = m.scale_factor();
    let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
    let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
    let x = mx + (mw - w) / 2.0;
    let y = match (top, bottom) {
        (Some(t), _) => my + t,
        (_, Some(b)) => my + mh - h - b,
        _ => my + (mh - h) / 2.0,
    };
    (x, y)
}

/// Cmd+Shift+5: open the toolbar, or stop the recording in progress.
pub fn capture_bar(app: &AppHandle) {
    if app.state::<RecState>().is_recording() {
        stop(app);
        return;
    }
    if let Some(w) = app.get_webview_window("capturebar") {
        let _ = w.close();
        return;
    }
    let (w, h) = (470.0, 58.0);
    let (x, y) = place(app, w, h, None, Some(60.0));
    if let Ok(win) = WebviewWindowBuilder::new(app, "capturebar", WebviewUrl::App("index.html#capturebar".into()))
        .title("MacWin 截圖與錄影")
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .build()
    {
        // Not excluded from capture: it closes itself before any capture starts.
        let _ = win.set_focus();
    }
}

fn close_window(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.close();
    }
}

fn open_pill(app: &AppHandle) {
    let (w, h) = (136.0, 42.0);
    let (x, y) = place(app, w, h, Some(12.0), None);
    if let Ok(win) = WebviewWindowBuilder::new(app, "recbar", WebviewUrl::App("index.html#recbar".into()))
        .title("MacWin 錄影中")
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .build()
    {
        exclude_from_capture(&win);
    }
}

fn notify(app: &AppHandle, ev: RecEvent) {
    let _ = app.emit("recording", ev);
}

/// Start recording the screen under the mouse, or a region chosen first.
pub fn start(app: &AppHandle, region: bool) -> Result<(), String> {
    let rec = app.state::<RecState>();
    if rec.is_recording() {
        return Err("已經在錄影".into());
    }
    {
        let mut busy = rec.busy.lock().unwrap();
        if *busy {
            return Err("錄影正在啟動".into());
        }
        *busy = true;
    }
    let cfg = app.state::<AppState>().engine()?.config().recorder;
    close_window(app, "capturebar");
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // Let the toolbar disappear before the desktop is frozen / recorded.
        std::thread::sleep(std::time::Duration::from_millis(250));
        let target = if region {
            match macwin_screenshot::select_region() {
                Some(r) => Target::Region(r),
                None => {
                    *app.state::<RecState>().busy.lock().unwrap() = false;
                    return;
                }
            }
        } else {
            Target::Screen
        };
        let result = Recording::start(target, &cfg, output_path(&cfg));
        let rec = app.state::<RecState>();
        *rec.busy.lock().unwrap() = false;
        match result {
            Ok(r) => {
                let info = r.info.clone();
                let clicks = if cfg.show_clicks { Clicks::start() } else { None };
                *rec.current.lock().unwrap() = Some((r, clicks));
                let _ = rec.tray_item.set_text("■ 停止錄影（⌘⇧5）");
                open_pill(&app);
                notify(
                    &app,
                    RecEvent::Started {
                        path: info.path,
                        width: info.width,
                        height: info.height,
                        hardware: info.hardware,
                        warnings: info.warnings,
                    },
                );
            }
            Err(error) => notify(&app, RecEvent::Failed { error }),
        }
    });
    Ok(())
}

/// Stop and finalize (on a worker thread). No-op when not recording.
pub fn stop(app: &AppHandle) {
    let rec = app.state::<RecState>();
    let Some((r, clicks)) = rec.current.lock().unwrap().take() else { return };
    drop(clicks);
    let _ = rec.tray_item.set_text("螢幕錄影…（⌘⇧5）");
    close_window(app, "recbar");
    let app = app.clone();
    std::thread::spawn(move || {
        let ev = match r.stop() {
            Ok(p) => {
                if let Ok(e) = app.state::<AppState>().engine() {
                    e.show_osd("錄影已儲存");
                }
                RecEvent::Saved { path: p.display().to_string() }
            }
            Err(error) => RecEvent::Failed { error },
        };
        notify(&app, ev);
    });
}

pub fn status(app: &AppHandle) -> Option<RecStatus> {
    let rec = app.state::<RecState>();
    let cur = rec.current.lock().unwrap();
    cur.as_ref().map(|(r, _)| RecStatus { elapsed_ms: r.elapsed().as_millis() as u64, path: r.info.path.clone() })
}

pub fn set_config(app: &AppHandle, recorder: RecordingConfig) -> Result<(), String> {
    let st = app.state::<AppState>();
    let engine = st.engine()?;
    let mut c = engine.config();
    c.recorder = recorder;
    engine.set_config(c);
    engine.config().save(&st.path)
}
