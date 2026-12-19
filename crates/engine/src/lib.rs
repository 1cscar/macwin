//! MacWin engine — WH_KEYBOARD_LL hook + SendInput remapping.
//!
//! Threads:
//! * **hook thread** — owns the low-level hook. The callback only runs the pure
//!   [`machine::Machine`] and `SendInput`s its output, so it always returns fast
//!   (Windows silently unhooks slow LL hooks).
//! * **IME thread** — only switches the input language (cross-process
//!   `SendMessageTimeout`), so a Caps Lock tap is never queued behind other work.
//! * **worker thread** — the OSD window, foreground tracking for the exclusion
//!   list / per-app tables, full-screen detection, screenshots.
//!
//! The hook and IME threads run at raised priority so remapping and language
//! switching stay instant even when the CPU is busy.

pub mod config;
pub mod keys;
pub mod machine;
mod caret;
mod source;

pub use config::{AppClass, Config, EngineConfig, GeneralConfig, ModKey, Shortcut};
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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, RwLock};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, InternalGetWindowText,
    GetWindowThreadProcessId, PostThreadMessageW, SetTimer, SetWindowsHookExW, TranslateMessage,
    EVENT_SYSTEM_FOREGROUND, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG,
    MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WM_APP, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_TIMER,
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
    EnabledChanged(bool),
    Osd(String),
    /// Language badge next to the text caret, if that was found.
    Badge(&'static str, Option<caret::Caret>),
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
    /// Foreground app class (AppClass as u8), read by the hook.
    app_class: AtomicU8,
    ime_tx: Mutex<Option<mpsc::Sender<ImeCmd>>>,
    listener: Listener,
}

/// Work for the IME thread.
enum ImeCmd {
    Toggle,
    Punctuation(macwin_ime::PunctKey),
    /// Re-apply the remembered language of this app (per-app state).
    Restore(String),
    Config(macwin_ime::ImeConfig),
}

fn app_class_from(v: u8) -> AppClass {
    match v {
        1 => AppClass::Terminal,
        2 => AppClass::Explorer,
        _ => AppClass::Default,
    }
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

/// Caps Lock toggle state as Windows sees it. `GetKeyState` is useless on the
/// hook thread (it never reads keyboard messages, so its view is frozen), so we
/// track every Caps Lock press that actually reaches Windows instead.
static CAPS_ON: AtomicBool = AtomicBool::new(false);
static CAPS_DOWN: AtomicBool = AtomicBool::new(false);

/// Read the real Caps Lock toggle by briefly sharing the foreground thread's
/// input state (its view is current; a background thread's is not).
/// Runs on a throw-away thread: attaching can stall on some windows, and that
/// must never hold up the engine.
fn sync_caps() {
    let _ = std::thread::Builder::new().name("macwin-caps-sync".into()).spawn(|| unsafe {
        use windows::Win32::System::Threading::AttachThreadInput;
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, PeekMessageW, PM_NOREMOVE};
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE); // own input queue
        let fg = GetForegroundWindow();
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let console = class == "ConsoleWindowClass" || class == "CASCADIA_HOSTING_WINDOW_CLASS";
        let me = GetCurrentThreadId();
        let tid = GetWindowThreadProcessId(fg, None);
        let attached = !console && tid != 0 && tid != me && AttachThreadInput(me, tid, true).as_bool();
        let on = GetKeyState(keys::VK_CAPITAL as i32) & 1 != 0;
        if attached {
            let _ = AttachThreadInput(me, tid, false);
        }
        if !CAPS_DOWN.load(Ordering::Acquire) {
            CAPS_ON.store(on, Ordering::Release);
        }
    });
}

/// A Caps Lock event that reaches Windows: a fresh press flips the toggle.
fn observe_caps(down: bool) {
    let was_down = CAPS_DOWN.swap(down, Ordering::AcqRel);
    if down && !was_down {
        CAPS_ON.fetch_xor(true, Ordering::AcqRel);
    }
}

/// `MACWIN_DEBUG_KEYS=1`: log every key event and decision to stderr.
fn debug_keys() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MACWIN_DEBUG_KEYS").is_some_and(|v| v == "1"))
}

/// `MACWIN_TEST_INJECTED=1`: also remap keys/clicks injected by *other* programs
/// (end-to-end tests drive the engine with SendInput). Our own output is tagged
/// and always skipped, so this cannot loop.
fn test_injected() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MACWIN_TEST_INJECTED").is_some_and(|v| v == "1"))
}

const WM_ENGINE: u32 = WM_APP + 1;
const TIMER_RESTORE_IME: usize = 0x4D57;

impl Shared {
    fn ime(&self, cmd: ImeCmd) {
        if let Some(tx) = self.ime_tx.lock().unwrap().as_ref() {
            let _ = tx.send(cmd);
        }
    }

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
            app_class: AtomicU8::new(0),
            ime_tx: Mutex::new(None),
            listener,
        });
        SHARED.set(shared.clone()).map_err(|_| "engine already started".to_string())?;

        let (itx, irx) = mpsc::channel::<ImeCmd>();
        *shared.ime_tx.lock().unwrap() = Some(itx);
        let ime_cfg = shared.config.read().unwrap().ime.clone();
        std::thread::Builder::new()
            .name("macwin-ime".into())
            .spawn(move || ime_main(irx, ime_cfg))
            .map_err(|e| e.to_string())?;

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
        source::start();
        caret::start();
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
        // Remapping must never wait for other work on a busy CPU.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), hinst, 0);
        if let Err(e) = hook {
            let _ = ready.send(Err(format!("無法安裝鍵盤 hook：{e}")));
            return;
        }
        // Mouse hook for Cmd+click; it returns immediately unless Command is held.
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);
        if debug_keys() {
            eprintln!("hook installed (keyboard ok, mouse {})", if mouse.is_ok() { "ok" } else { "failed" });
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
        if debug_keys() {
            eprintln!("raw vk={:#04x} flags={:#x} extra={:#x}", kb.vkCode, kb.flags.0, kb.dwExtraInfo);
        }
        let foreign = kb.flags.0 & LLKHF_INJECTED.0 != 0 && !test_injected();
        // A remote tool's keys come as real key codes; VK_PACKET is text some program types.
        let web = foreign && source::injecting_tool() && kb.vkCode != keys::VK_PACKET as u32;
        let injected = kb.dwExtraInfo == INJECT_TAG || (foreign && !web);
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let is_caps = kb.vkCode == keys::VK_CAPITAL as u32;
        if injected && is_caps {
            observe_caps(down); // our own Caps Lock taps / other programs'
        }
        if let (false, Some(sh)) = (injected, SHARED.get()) {
            let enabled = sh.enabled.load(Ordering::Acquire);
            let mut ctx = hook_ctx(sh, kb.time, enabled);
            if web {
                ctx.remote = true;
                ctx.injected = true;
            }
            let (d, held) = match sh.machine.lock() {
                Ok(mut m) => {
                    let d = m.on_key(kb.vkCode as u16, down, ctx);
                    let held = if d.inject.is_empty() { Vec::new() } else { m.held_roles() };
                    (d, held)
                }
                Err(_) => return CallNextHookEx(HHOOK::default(), code, wp, lp),
            };
            if debug_keys() {
                eprintln!("key vk={:#04x} down={down} inj={} flags={:#x} → pass={} inject={:?} action={:?}", kb.vkCode, kb.flags.0 & LLKHF_INJECTED.0 != 0, kb.flags.0, d.pass, d.inject, d.action);
            }
            if !d.inject.is_empty() {
                // Lift held Cmd/Option in Windows' key state first (masked, so no
                // menu bar / Start menu), then the mapped keys.
                let mut out: Vec<Out> = held
                    .iter()
                    .flat_map(|&vk| [Out::Down(keys::VK_MASK), Out::Up(keys::VK_MASK), Out::Up(vk)])
                    .collect();
                out.extend_from_slice(&d.inject);
                send(&out);
            }
            match d.action {
                Some(Action::ToggleEnabled) => {
                    let on = !enabled;
                    sh.enabled.store(on, Ordering::Release);
                    sh.config.write().unwrap().engine.enabled = on;
                    sh.post(Cmd::EnabledChanged(on));
                }
                Some(a) => run_action(sh, a),
                None => {}
            }
            if !d.pass {
                return LRESULT(1);
            }
            if is_caps {
                observe_caps(down);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

fn hook_ctx(sh: &Shared, time: u32, enabled: bool) -> Ctx {
    Ctx {
        time,
        active: enabled && !sh.excluded.load(Ordering::Acquire) && !sh.fullscreen.load(Ordering::Acquire),
        caps_on: CAPS_ON.load(Ordering::Acquire),
        app: app_class_from(sh.app_class.load(Ordering::Relaxed)),
        snip: macwin_screenshot::native::active(),
        remote: source::remote(),
        injected: false,
    }
}

/// Side effects of a key (never blocks the hook: slow work goes to other threads).
fn run_action(sh: &Shared, a: Action) {
    match a {
        Action::ToggleEnabled => {}
        Action::ToggleIme => sh.ime(ImeCmd::Toggle),
        Action::Punctuation(key) => sh.ime(ImeCmd::Punctuation(key)),
        Action::Capture(mode, clip) => sh.post(Cmd::Capture(mode, clip, 0)),
        Action::CaptureBar => sh.post(Cmd::Event(EngineEvent::CaptureBar)),
        Action::Minimize => unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_MINIMIZE};
            let _ = ShowWindowAsync(GetForegroundWindow(), SW_MINIMIZE);
        },
        Action::LockScreen => {
            std::thread::spawn(|| unsafe {
                let _ = windows::Win32::System::Shutdown::LockWorkStation();
            });
        }
        Action::SnipToggleWindow => {
            std::thread::spawn(macwin_screenshot::native::toggle_window_mode);
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let (button, down) = match wp.0 as u32 {
            WM_LBUTTONDOWN => (0, true),
            WM_LBUTTONUP => (0, false),
            WM_RBUTTONDOWN => (1, true),
            WM_RBUTTONUP => (1, false),
            WM_MBUTTONDOWN => (2, true),
            WM_MBUTTONUP => (2, false),
            _ => return CallNextHookEx(HHOOK::default(), code, wp, lp),
        };
        let ms = &*(lp.0 as *const MSLLHOOKSTRUCT);
        let foreign = ms.flags & LLMHF_INJECTED != 0 && !test_injected();
        let web = foreign && source::injecting_tool();
        let injected = ms.dwExtraInfo == INJECT_TAG || (foreign && !web);
        if let (false, Some(sh)) = (injected, SHARED.get()) {
            let mut ctx = hook_ctx(sh, ms.time, sh.enabled.load(Ordering::Acquire));
            ctx.injected = web;
            let d = match sh.machine.lock() {
                Ok(mut m) => m.on_mouse(button, down, ctx),
                Err(_) => return CallNextHookEx(HHOOK::default(), code, wp, lp),
            };
            if !d.inject.is_empty() {
                send(&d.inject);
            }
            if !d.pass {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

fn mouse_input(flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, dwExtraInfo: INJECT_TAG, ..Default::default() } },
    }
}

fn unicode_input(ch: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: ch, dwFlags: flags, time: 0, dwExtraInfo: INJECT_TAG } },
    }
}

fn send(outs: &[Out]) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(outs.len() + 2);
    for o in outs {
        let (vk, up) = match *o {
            Out::Down(v) => (v, false),
            Out::Up(v) => (v, true),
            Out::Char(c) => {
                inputs.push(unicode_input(c, false));
                inputs.push(unicode_input(c, true));
                continue;
            }
            Out::MouseDown(b) | Out::MouseUp(b) => {
                let down = matches!(o, Out::MouseDown(_));
                inputs.push(mouse_input(match (b, down) {
                    (0, true) => MOUSEEVENTF_LEFTDOWN,
                    (0, false) => MOUSEEVENTF_LEFTUP,
                    (1, true) => MOUSEEVENTF_RIGHTDOWN,
                    (1, false) => MOUSEEVENTF_RIGHTUP,
                    (_, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (_, false) => MOUSEEVENTF_MIDDLEUP,
                }));
                continue;
            }
        };
        inputs.push({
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
        });
    }
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

// ──────────────────────────── worker thread ────────────────────────────

struct Worker {
    osd: Option<Osd>,
}

// ───────────────────────────── IME thread ──────────────────────────────

fn ime_main(rx: mpsc::Receiver<ImeCmd>, cfg: macwin_ime::ImeConfig) {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let mut ime = ImeBridge::new();
    ime.config = cfg;
    for cmd in rx {
        let Some(sh) = SHARED.get() else { continue };
        let lang = match cmd {
            ImeCmd::Config(c) => {
                ime.config = c;
                continue;
            }
            ImeCmd::Toggle => {
                let app = sh.foreground.lock().unwrap().clone();
                let lang = ime.toggle(&app);
                caret::show_badge(if lang == ImeLanguage::Chinese { "注" } else { "A" });
                Some(lang)
            }
            ImeCmd::Punctuation(key) => {
                let symbol = key.option.then(|| config::option_symbol(key.vk, key.shift.is_some())).flatten();
                macwin_ime::type_punctuation(key, symbol);
                continue;
            }
            ImeCmd::Restore(app) => ime.restore(&app),
        };
        if let Some(lang) = lang {
            *sh.last_ime.lock().unwrap() = Some(lang);
            sh.post(Cmd::Event(EngineEvent::Ime(lang)));
        }
    }
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

fn worker_main(ready: mpsc::Sender<Result<(), String>>) {
    let sh = SHARED.get().expect("shared").clone();
    let osd_cfg = sh.config.read().unwrap().osd.clone();
    WORKER.with(|w| *w.borrow_mut() = Some(Worker { osd: Osd::create(osd_cfg) }));
    unsafe {
        sh.worker_tid.store(GetCurrentThreadId(), Ordering::Release);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        sync_caps();
        update_foreground(GetForegroundWindow(), &sh);
        find_remote_tool(&sh);
        let _ = ready.send(Ok(()));
        let mut ticks = 0u32;
        let fs_timer = SetTimer(None, 0, 1500, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.0.is_null() && msg.message == WM_ENGINE {
                drain(&sh);
                continue;
            }
            if msg.hwnd.0.is_null() && msg.message == WM_TIMER && msg.wParam.0 == fs_timer {
                check_fullscreen(&sh);
                ticks += 1;
                if ticks.is_multiple_of(3) {
                    find_remote_tool(&sh);
                }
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
                Cmd::Badge(text, caret) => {
                    if let Some(o) = &w.osd {
                        o.show_badge(text, caret);
                    }
                }
                Cmd::Capture(mode, clip, delay) => {
                    let cfg = sh.config.read().unwrap().screenshot.clone();
                    let _ = std::thread::Builder::new().name("macwin-capture".into()).spawn(move || {
                        if delay > 0 {
                            std::thread::sleep(std::time::Duration::from_millis(delay as u64));
                        }
                        // Windows' own tools; built-in capture for clipboard-only
                        // full screen and as the fallback.
                        if cfg.native {
                            use macwin_screenshot::native;
                            let mark = native::Mark::now();
                            let opened = match (mode, clip) {
                                (CaptureMode::Fullscreen, false) => {
                                    native::fullscreen();
                                    true
                                }
                                (CaptureMode::Region, _) => native::open(false),
                                (CaptureMode::Window, _) => native::open(true),
                                _ => false,
                            };
                            if opened {
                                // Like macOS: the file lands on the Desktop (or the configured
                                // folder); the clipboard-only shortcut keeps no file at all.
                                let dest = (!clip).then(|| macwin_screenshot::save_dir(&cfg));
                                let saved = native::collect(&mark, mode != CaptureMode::Fullscreen, dest.as_deref());
                                if let (Some(p), Some(sh)) = (saved, SHARED.get()) {
                                    (sh.listener)(EngineEvent::Capture(CaptureEvent::Saved { path: p.display().to_string() }));
                                }
                                return;
                            }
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
                    sh.ime(ImeCmd::Config(c.ime.clone()));
                    if let Some(o) = &mut w.osd {
                        o.config = c.osd.clone();
                    }
                    drop(c);
                    unsafe { update_foreground(GetForegroundWindow(), sh) };
                    find_remote_tool(sh);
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
        note_own_window(hwnd);
        sync_caps();
        let changed = update_foreground(hwnd, sh);
        if changed && sh.config.read().unwrap().ime.per_app_state {
            // Give the new window a moment to set up its input context.
            SetTimer(None, TIMER_RESTORE_IME, 120, None);
        }
    }
}

/// Call when one of this process's windows gains or loses focus, so Mac keys
/// work inside it right away (foreground events for our own windows can go missing).
pub fn own_focus_changed() {
    unsafe { note_own_window(GetForegroundWindow()) };
}

unsafe fn note_own_window(hwnd: HWND) {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    source::own_window_in_front(pid == std::process::id());
}

/// Is one of the remote-control tools that type through SendInput running?
fn find_remote_tool(sh: &Shared) {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let names = {
        let c = sh.config.read().unwrap();
        if c.engine.remote_mac { c.engine.remote_apps.clone() } else { Vec::new() }
    };
    let mut found = false;
    if !names.is_empty() {
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more && !found {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let exe = String::from_utf16_lossy(&e.szExeFile[..n]);
                found = names.iter().any(|p| config::glob_match(p, &exe));
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }
    source::set_injecting_tool(found);
}

/// Exclusive/borderless full-screen D3D apps and presentation mode pause the engine.
fn check_fullscreen(sh: &Shared) {
    own_focus_changed();
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let exe = sh.foreground.lock().unwrap().clone();
    let on = sh.config.read().unwrap().engine.auto_disable_fullscreen
        && !macwin_screenshot::native::active()
        && !is_regular_app(&exe)
        && match unsafe { SHQueryUserNotificationState() } {
            Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE => true,
            // "Busy" = some app is full screen. Only borderless windows covering
            // the whole monitor count (games), not browsers / players / editors.
            Ok(s) if s == QUNS_BUSY => unsafe { foreground_covers_monitor() },
            _ => false,
        };
    if sh.fullscreen.swap(on, Ordering::AcqRel) != on {
        let excluded = sh.excluded.load(Ordering::Acquire);
        (sh.listener)(EngineEvent::Foreground { exe, excluded, fullscreen: on });
    }
}

/// Apps that go full screen but are not games: keep the Mac keys working there.
fn is_regular_app(exe: &str) -> bool {
    const REGULAR: &[&str] = &[
        "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe",
        "code.exe", "cursor.exe", "devenv.exe", "idea64.exe", "pycharm64.exe", "notepad.exe",
        "winword.exe", "excel.exe", "powerpnt.exe", "onenote.exe", "outlook.exe", "acrobat.exe",
        "vlc.exe", "mpv.exe", "potplayermini64.exe", "wmplayer.exe", "microsoft.media.player.exe",
        "teams.exe", "ms-teams.exe", "zoom.exe", "slack.exe", "discord.exe", "line.exe", "telegram.exe",
        "explorer.exe", "snippingtool.exe", "screenclippinghost.exe", "macwin-app.exe",
        "windowsterminal.exe", "photos.exe", "obsidian.exe", "notion.exe", "figma.exe",
    ];
    REGULAR.iter().any(|r| exe.eq_ignore_ascii_case(r))
}

unsafe fn foreground_covers_monitor() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowRect};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongW, GWL_STYLE, WS_CAPTION};
    let fg = GetForegroundWindow();
    if fg.0.is_null() || fg == GetShellWindow() {
        return false;
    }
    // Windowed apps keep their title bar; borderless games don't.
    if GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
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
    sh.ime(ImeCmd::Restore(app));
}

/// Refresh foreground exe / exclusion flag. Returns whether the exe changed.
unsafe fn update_foreground(hwnd: HWND, sh: &Shared) -> bool {
    let (exe, title) = window_identity(hwnd);
    if exe.is_empty() {
        return false;
    }
    let (excluded, class) = {
        let c = sh.config.read().unwrap();
        (config::is_excluded(&c.engine.exclusions, &exe, &title), AppClass::of(&exe, &c.engine.terminal_apps))
    };
    sh.app_class.store(class as u8, Ordering::Relaxed);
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
