//! MacWin engine — WH_KEYBOARD_LL hook + SendInput remapping.
//!
//! Threads:
//! * **hook thread** — owns the low-level hook. The callback only runs the pure
//!   [`machine::Machine`] and `SendInput`s its output, so it always returns fast
//!   (Windows silently unhooks slow LL hooks).
//! * **worker thread** — everything that may block: IME toggling (cross-process
//!   `SendMessageTimeout`), the OSD window, foreground tracking for the exclusion
//!   list and per-app IME state.

pub mod config;
pub mod keys;
pub mod machine;

pub use config::{Config, EngineConfig, ModKey, Shortcut};
pub use macwin_ime::{ImeConfig, ImeLanguage, ToggleMethod};
pub use macwin_osd::{OsdConfig, OsdMessage};
pub use macwin_recorder::{EncoderPreset, RecordingConfig};
pub use macwin_screenshot::{copy_png, save_png, CaptureMode, ScreenshotConfig};

use config::compile;
use machine::{Action, Ctx, Machine, Out};
use macwin_ime::{ImeBridge, INJECT_TAG};
use macwin_osd::Osd;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, RwLock};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, InternalGetWindowText,
    GetWindowThreadProcessId, PostThreadMessageW, SetTimer, SetWindowsHookExW, TranslateMessage,
    EVENT_SYSTEM_FOREGROUND, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_APP, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
};

/// Notifications for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum EngineEvent {
    Enabled(bool),
    Ime(ImeLanguage),
    Foreground { exe: String, excluded: bool, fullscreen: bool },
    Capture(CaptureEvent),
    /// Cmd+Shift+5 pressed.
    CaptureBar,
}

/// Result of a screenshot, for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureEvent {
    Saved { path: String },
    Copied,
    /// Thumbnail clicked: open the annotator on `temp`, save to `target`.
    Annotate { temp: String, target: String },
    Failed { error: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub enabled: bool,
    pub excluded: bool,
    /// Paused because a full-screen game is in front.
    pub fullscreen: bool,
    pub foreground: String,
    pub ime: Option<ImeLanguage>,
}

type Listener = Box<dyn Fn(EngineEvent) + Send + Sync>;

enum Cmd {
    ToggleIme,
    EnabledChanged(bool),
    Osd(String),
    Reconfigure,
    Capture(CaptureMode, bool, u32),
    Event(EngineEvent),
}

struct Shared {
    config: RwLock<Config>,
    machine: Mutex<Machine>,
    enabled: AtomicBool,
    excluded: AtomicBool,
    /// Full-screen game / presentation in front (auto-pause).
    fullscreen: AtomicBool,
    worker_tid: AtomicU32,
    queue: Mutex<VecDeque<Cmd>>,
    foreground: Mutex<String>,
    last_ime: Mutex<Option<ImeLanguage>>,
    listener: Listener,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

const WM_ENGINE: u32 = WM_APP + 1;
const TIMER_RESTORE_IME: usize = 0x4D57;

impl Shared {
    fn post(&self, cmd: Cmd) {
        self.queue.lock().unwrap().push_back(cmd);
        let tid = self.worker_tid.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_ENGINE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Handle to the running engine (one per process).
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Install the hook and start the worker. Returns config warnings alongside.
    pub fn start(config: Config, listener: Listener) -> Result<(Engine, Vec<String>), String> {
        let (compiled, warnings) = compile(&config);
        let shared = Arc::new(Shared {
            enabled: AtomicBool::new(config.engine.enabled),
            config: RwLock::new(config),
            machine: Mutex::new(Machine::new(Arc::new(compiled))),
            excluded: AtomicBool::new(false),
            fullscreen: AtomicBool::new(false),
            worker_tid: AtomicU32::new(0),
            queue: Mutex::new(VecDeque::new()),
            foreground: Mutex::new(String::new()),
            last_ime: Mutex::new(None),
            listener,
        });
        SHARED.set(shared.clone()).map_err(|_| "engine already started".to_string())?;

        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let tx2 = tx.clone();
        std::thread::Builder::new()
            .name("macwin-worker".into())
            .spawn(move || worker_main(tx2))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())??;
        std::thread::Builder::new()
            .name("macwin-hook".into())
            .spawn(move || hook_main(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())??;
        Ok((Engine { shared }, warnings))
    }

    pub fn config(&self) -> Config {
        let mut c = self.shared.config.read().unwrap().clone();
        c.engine.enabled = self.enabled();
        c
    }

    /// Apply a new configuration live. Returns warnings for skipped entries.
    pub fn set_config(&self, config: Config) -> Vec<String> {
        let (compiled, warnings) = compile(&config);
        let enabled = config.engine.enabled;
        self.shared.machine.lock().unwrap().set_config(Arc::new(compiled));
        *self.shared.config.write().unwrap() = config;
        self.shared.post(Cmd::Reconfigure);
        if self.shared.enabled.swap(enabled, Ordering::AcqRel) != enabled {
            self.shared.post(Cmd::EnabledChanged(enabled));
        }
        warnings
    }

    pub fn enabled(&self) -> bool {
        self.shared.enabled.load(Ordering::Acquire)
    }

    pub fn set_enabled(&self, on: bool) {
        if self.shared.enabled.swap(on, Ordering::AcqRel) != on {
            self.shared.config.write().unwrap().engine.enabled = on;
            self.shared.post(Cmd::EnabledChanged(on));
        }
    }

    pub fn show_osd(&self, text: impl Into<String>) {
        self.shared.post(Cmd::Osd(text.into()));
    }

    /// Take a screenshot (also what Cmd+Shift+3/4 do). `delay_ms` lets the UI hide first.
    pub fn capture(&self, mode: CaptureMode, clipboard_only: bool, delay_ms: u32) {
        self.shared.post(Cmd::Capture(mode, clipboard_only, delay_ms));
    }

    pub fn status(&self) -> Status {
        Status {
            enabled: self.enabled(),
            excluded: self.shared.excluded.load(Ordering::Acquire),
            fullscreen: self.shared.fullscreen.load(Ordering::Acquire),
            foreground: self.shared.foreground.lock().unwrap().clone(),
            ime: *self.shared.last_ime.lock().unwrap(),
        }
    }
}

// ───────────────────────────── hook thread ─────────────────────────────

fn hook_main(ready: mpsc::Sender<Result<(), String>>) {
    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), hinst, 0);
        if let Err(e) = hook {
            let _ = ready.send(Err(format!("無法安裝鍵盤 hook：{e}")));
            return;
        }
        let _ = ready.send(Ok(()));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn ll_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags.0 & LLKHF_INJECTED.0 != 0 || kb.dwExtraInfo == INJECT_TAG;
        if let (false, Some(sh)) = (injected, SHARED.get()) {
            let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let enabled = sh.enabled.load(Ordering::Acquire);
            let ctx = Ctx {
                time: kb.time,
                active: enabled && !sh.excluded.load(Ordering::Acquire) && !sh.fullscreen.load(Ordering::Acquire),
                caps_on: GetKeyState(keys::VK_CAPITAL as i32) & 1 != 0,
            };
            let d = match sh.machine.lock() {
                Ok(mut m) => m.on_key(kb.vkCode as u16, down, ctx),
                Err(_) => return CallNextHookEx(HHOOK::default(), code, wp, lp),
            };
            if !d.inject.is_empty() {
                send(&d.inject);
            }
            match d.action {
                Some(Action::ToggleEnabled) => {
                    let on = !enabled;
                    sh.enabled.store(on, Ordering::Release);
                    sh.config.write().unwrap().engine.enabled = on;
                    sh.post(Cmd::EnabledChanged(on));
                }
                Some(Action::ToggleIme) => sh.post(Cmd::ToggleIme),
                Some(Action::Capture(mode, clip)) => sh.post(Cmd::Capture(mode, clip, 0)),
                Some(Action::CaptureBar) => sh.post(Cmd::Event(EngineEvent::CaptureBar)),
                None => {}
            }
            if !d.pass {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

fn send(outs: &[Out]) {
    let inputs: Vec<INPUT> = outs
        .iter()
        .map(|o| {
            let (vk, up) = match *o {
                Out::Down(v) => (v, false),
                Out::Up(v) => (v, true),
            };
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            if keys::is_extended(vk) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: INJECT_TAG },
                },
            }
        })
        .collect();
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

// ──────────────────────────── worker thread ────────────────────────────

struct Worker {
    osd: Option<Osd>,
    ime: ImeBridge,
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

fn worker_main(ready: mpsc::Sender<Result<(), String>>) {
    let sh = SHARED.get().expect("shared").clone();
    let (osd_cfg, ime_cfg) = {
        let c = sh.config.read().unwrap();
        (c.osd.clone(), c.ime.clone())
    };
    let mut ime = ImeBridge::new();
    ime.config = ime_cfg;
    WORKER.with(|w| *w.borrow_mut() = Some(Worker { osd: Osd::create(osd_cfg), ime }));
    unsafe {
        sh.worker_tid.store(GetCurrentThreadId(), Ordering::Release);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        update_foreground(GetForegroundWindow(), &sh);
        let _ = ready.send(Ok(()));
        let fs_timer = SetTimer(None, 0, 1500, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.0.is_null() && msg.message == WM_ENGINE {
                drain(&sh);
                continue;
            }
            if msg.hwnd.0.is_null() && msg.message == WM_TIMER && msg.wParam.0 == fs_timer {
                check_fullscreen(&sh);
                continue;
            }
            if msg.hwnd.0.is_null() && msg.message == WM_TIMER && msg.wParam.0 != 0 {
                windows::Win32::UI::WindowsAndMessaging::KillTimer(None, msg.wParam.0).ok();
                restore_ime(&sh);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn drain(sh: &Shared) {
    loop {
        let cmd = sh.queue.lock().unwrap().pop_front();
        let Some(cmd) = cmd else { break };
        WORKER.with(|w| {
            let mut w = w.borrow_mut();
            let Some(w) = w.as_mut() else { return };
            match cmd {
                Cmd::ToggleIme => {
                    let app = sh.foreground.lock().unwrap().clone();
                    let lang = w.ime.toggle(&app);
                    *sh.last_ime.lock().unwrap() = Some(lang);
                    if let Some(o) = &w.osd {
                        o.show(if lang == ImeLanguage::Chinese { OsdMessage::Chinese } else { OsdMessage::LatinA });
                    }
                    (sh.listener)(EngineEvent::Ime(lang));
                }
                Cmd::EnabledChanged(on) => {
                    if let Some(o) = &w.osd {
                        o.show(if on { OsdMessage::Enabled } else { OsdMessage::Disabled });
                    }
                    (sh.listener)(EngineEvent::Enabled(on));
                }
                Cmd::Osd(text) => {
                    if let Some(o) = &w.osd {
                        o.show_text(&text);
                    }
                }
                Cmd::Capture(mode, clip, delay) => {
                    let cfg = sh.config.read().unwrap().screenshot.clone();
                    let _ = std::thread::Builder::new().name("macwin-capture".into()).spawn(move || {
                        if delay > 0 {
                            std::thread::sleep(std::time::Duration::from_millis(delay as u64));
                        }
                        let ev = match macwin_screenshot::run(mode, clip, &cfg) {
                            macwin_screenshot::Outcome::Saved(p) => CaptureEvent::Saved { path: p.display().to_string() },
                            macwin_screenshot::Outcome::Copied => {
                                if let Some(sh) = SHARED.get() {
                                    sh.post(Cmd::Osd("已複製到剪貼簿".into()));
                                }
                                CaptureEvent::Copied
                            }
                            macwin_screenshot::Outcome::Annotate { temp, target } => CaptureEvent::Annotate {
                                temp: temp.display().to_string(),
                                target: target.display().to_string(),
                            },
                            macwin_screenshot::Outcome::Failed(error) => CaptureEvent::Failed { error },
                            macwin_screenshot::Outcome::Cancelled => return,
                        };
                        if let Some(sh) = SHARED.get() {
                            (sh.listener)(EngineEvent::Capture(ev));
                        }
                    });
                }
                Cmd::Event(ev) => (sh.listener)(ev),
                Cmd::Reconfigure => {
                    let c = sh.config.read().unwrap();
                    w.ime.config = c.ime.clone();
                    if let Some(o) = &mut w.osd {
                        o.config = c.osd.clone();
                    }
                    drop(c);
                    unsafe { update_foreground(GetForegroundWindow(), sh) };
                }
            }
        });
    }
}

unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(sh) = SHARED.get() {
        let changed = update_foreground(hwnd, sh);
        if changed && sh.config.read().unwrap().ime.per_app_state {
            // Give the new window a moment to set up its input context.
            SetTimer(None, TIMER_RESTORE_IME, 120, None);
        }
    }
}

/// Exclusive/borderless full-screen D3D apps and presentation mode pause the engine.
fn check_fullscreen(sh: &Shared) {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let on = sh.config.read().unwrap().engine.auto_disable_fullscreen
        && match unsafe { SHQueryUserNotificationState() } {
            Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE => true,
            // "Busy" is also reported in odd shell states: confirm the foreground
            // window really covers its whole monitor (borderless full-screen games).
            Ok(s) if s == QUNS_BUSY => unsafe { foreground_covers_monitor() },
            _ => false,
        };
    if sh.fullscreen.swap(on, Ordering::AcqRel) != on {
        let exe = sh.foreground.lock().unwrap().clone();
        let excluded = sh.excluded.load(Ordering::Acquire);
        (sh.listener)(EngineEvent::Foreground { exe, excluded, fullscreen: on });
    }
}

unsafe fn foreground_covers_monitor() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowRect};
    let fg = GetForegroundWindow();
    if fg.0.is_null() || fg == GetShellWindow() {
        return false;
    }
    let mut r = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetWindowRect(fg, &mut r).is_ok()
        && GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
        && r.left <= mi.rcMonitor.left
        && r.top <= mi.rcMonitor.top
        && r.right >= mi.rcMonitor.right
        && r.bottom >= mi.rcMonitor.bottom
}

fn restore_ime(sh: &Shared) {
    let app = sh.foreground.lock().unwrap().clone();
    WORKER.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            if let Some(lang) = w.ime.restore(&app) {
                *sh.last_ime.lock().unwrap() = Some(lang);
                (sh.listener)(EngineEvent::Ime(lang));
            }
        }
    });
}

/// Refresh foreground exe / exclusion flag. Returns whether the exe changed.
unsafe fn update_foreground(hwnd: HWND, sh: &Shared) -> bool {
    let (exe, title) = window_identity(hwnd);
    if exe.is_empty() {
        return false;
    }
    let excluded = config::is_excluded(&sh.config.read().unwrap().engine.exclusions, &exe, &title);
    let was_excluded = sh.excluded.swap(excluded, Ordering::AcqRel);
    let changed = {
        let mut fg = sh.foreground.lock().unwrap();
        let changed = *fg != exe;
        *fg = exe.clone();
        changed
    };
    if changed || was_excluded != excluded {
        (sh.listener)(EngineEvent::Foreground { exe, excluded, fullscreen: sh.fullscreen.load(Ordering::Acquire) });
    }
    changed
}

/// (exe file name, window title) of a top-level window.
unsafe fn window_identity(hwnd: HWND) -> (String, String) {
    if hwnd.0.is_null() {
        return (String::new(), String::new());
    }
    let mut buf = [0u16; 512];
    // InternalGetWindowText never sends WM_GETTEXT, so it cannot block on a
    // busy window (including our own UI thread while it waits for the engine).
    let n = InternalGetWindowText(hwnd, &mut buf);
    let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let mut exe = String::new();
    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len).is_ok() {
            let full = String::from_utf16_lossy(&path[..len as usize]);
            exe = full.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        }
        let _ = CloseHandle(h);
    }
    (exe, title)
}
