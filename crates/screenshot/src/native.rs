//! Windows' own screenshot tools, driven like macOS:
//! * Cmd+Shift+3 → Win+PrintScreen (saved to Pictures\Screenshots).
//! * Cmd+Shift+4 → the Snipping Tool overlay (Win+Shift+S) in rectangle mode;
//!   Space switches it to window mode, then a left click captures that window.
//!
//! The overlay's mode drop-down is driven through UI Automation using its
//! AutomationId (`SnippingModeComboBox`), which does not depend on the UI language.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static WINDOW_MODE: AtomicBool = AtomicBool::new(false);
/// Localized names of the mode items, learned the first time the list is opened.
static MODE_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Serializes mode changes: a Space pressed while the overlay is still being
/// put into rectangle mode must apply after that, not race it.
static MODE_LOCK: Mutex<()> = Mutex::new(());

const MODE_RECT: usize = 0;
const MODE_WINDOW: usize = 1;

/// The overlay we opened is on screen (the keyboard hook routes Space to us).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

fn key(vk: u16, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if vk == 0x5B || vk == 0x2C {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0x4D41_4357 },
        },
    }
}

fn chord(vks: &[u16]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // The user is still holding the trigger (Cmd = Alt, Shift, maybe Ctrl). Windows
    // tracks Alt as down even though our hook hid it from apps, so lift all of
    // them, or it would see e.g. Win+Alt+PrintScreen (a Game Bar shortcut).
    // Shift/Ctrl reach Windows normally, so their state is readable; Alt (Cmd)
    // was hidden by our hook and must be lifted unconditionally — behind a
    // no-op mask key so a lone Alt release can't open a menu bar.
    let mut v: Vec<INPUT> = vec![key(0xE8, false), key(0xE8, true), key(0xA4, true), key(0xA5, true)];
    v.extend(
        [0xA0u16, 0xA1, 0xA2, 0xA3]
            .into_iter()
            .filter(|&k| !vks.contains(&k) && unsafe { GetAsyncKeyState(k as i32) } < 0)
            .map(|k| key(k, true)),
    );
    v.extend(vks.iter().map(|&k| key(k, false)));
    v.extend(vks.iter().rev().map(|&k| key(k, true)));
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Cmd+Shift+3: Windows' own full-screen screenshot (Win+PrintScreen).
pub fn fullscreen() {
    chord(&[0x5B, 0x2C]);
}

fn exe_of(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let s = String::from_utf16_lossy(&buf[..len as usize]);
        s.rsplit('\\').next().unwrap_or("").to_string()
    }
}

/// The Snipping Tool overlay window(s) currently up (z-order).
fn overlays() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Vec<HWND>);
        if !IsWindowVisible(h).as_bool() {
            return true.into();
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class);
        if String::from_utf16_lossy(&class[..n.max(0) as usize]) != "XamlWindow" {
            return true.into();
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        // The overlay covers the screen; Snipping Tool's own editor window does not.
        if r.right - r.left < 400 || !exe_of(h).eq_ignore_ascii_case("SnippingTool.exe") {
            return true.into();
        }
        out.push(h);
        true.into()
    }
    let mut found = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

fn find_overlay() -> Option<HWND> {
    overlays().into_iter().next()
}

/// Set the mode on whichever overlay window hosts the mode box.
fn set_mode_any(index: usize) -> bool {
    overlays().into_iter().any(|h| set_mode(h, index).is_ok())
}

fn bstr_eq(b: windows::core::Result<windows::core::BSTR>, want: &str) -> bool {
    b.map(|s| s == want).unwrap_or(false)
}

/// Select mode `index` (0 rectangle, 1 window, 2 full screen, 3 freeform) in the overlay.
fn set_mode(hwnd: HWND, index: usize) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = uia.ElementFromHandle(hwnd)?;
        let all = root.FindAll(TreeScope_Descendants, &uia.CreateTrueCondition()?)?;
        let mut combo = None;
        for i in 0..all.Length()? {
            let e = all.GetElement(i)?;
            if bstr_eq(e.CurrentAutomationId(), "SnippingModeComboBox") {
                combo = Some(e);
                break;
            }
        }
        let combo = combo.ok_or_else(|| windows::core::Error::new(windows::core::HRESULT(0x80070490u32 as i32), "mode box not found"))?;

        // Already in that mode? (Compare with the names learned earlier, no flicker.)
        {
            let names = MODE_NAMES.lock().unwrap();
            if let (Some(want), Ok(sel)) = (names.get(index), combo.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)) {
                if let Ok(arr) = sel.GetCurrentSelection() {
                    if arr.Length().unwrap_or(0) > 0 && bstr_eq(arr.GetElement(0)?.CurrentName(), want) {
                        return Ok(());
                    }
                }
            }
        }

        let ec: IUIAutomationExpandCollapsePattern = combo.GetCurrentPatternAs(UIA_ExpandCollapsePatternId)?;
        ec.Expand()?;
        let item_cond = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::core::VARIANT::from(UIA_ListItemControlTypeId.0))?;
        // The list fills in asynchronously.
        let deadline = Instant::now() + Duration::from_millis(400);
        let items = loop {
            let items = combo.FindAll(TreeScope_Descendants, &item_cond)?;
            if items.Length()? > index as i32 || Instant::now() > deadline {
                break items;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        {
            let mut names = MODE_NAMES.lock().unwrap();
            if names.is_empty() {
                for i in 0..items.Length()? {
                    names.push(items.GetElement(i)?.CurrentName().map(|b| b.to_string()).unwrap_or_default());
                }
            }
        }
        let item = items.GetElement(index as i32)?;
        let sel: IUIAutomationSelectionItemPattern = item.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
        sel.Select()?;
        // Hand keyboard focus back to the overlay itself.
        let _ = ec.Collapse();
        let _ = root.cast::<IUIAutomationElement>()?.SetFocus();
        Ok(())
    }
}

/// Cmd+Shift+4: open the native overlay in rectangle (or window) mode.
/// Blocks until the overlay is up (≤ 1.5 s). Returns false if it never appeared
/// (Snipping Tool missing, shell not running…), so the caller can fall back.
pub fn open(window_mode: bool) -> bool {
    if active() {
        return true;
    }
    chord(&[0x5B, 0xA0, 0x53]); // Win+Shift+S
    let deadline = Instant::now() + Duration::from_millis(1500);
    let hwnd = loop {
        if let Some(h) = find_overlay() {
            break h;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    {
        let _g = MODE_LOCK.lock().unwrap();
        WINDOW_MODE.store(window_mode, Ordering::Release);
        ACTIVE.store(true, Ordering::Release);
        let _ = hwnd;
        let _ = set_mode_any(if window_mode { MODE_WINDOW } else { MODE_RECT });
    }
    // Watch for the overlay to close (capture taken or cancelled).
    // Watch for the overlay to close (capture taken or cancelled). Switching
    // modes may swap the overlay window, so any overlay counts as "still open".
    std::thread::spawn(|| {
        let mut gone = 0;
        while gone < 3 {
            gone = if find_overlay().is_some() { 0 } else { gone + 1 };
            std::thread::sleep(Duration::from_millis(40));
        }
        ACTIVE.store(false, Ordering::Release);
    });
    true
}

/// Space while the overlay is up: rectangle ⇄ window.
pub fn toggle_window_mode() {
    let _g = MODE_LOCK.lock().unwrap();
    if find_overlay().is_none() {
        ACTIVE.store(false, Ordering::Release);
        return;
    }
    let window = !WINDOW_MODE.load(Ordering::Acquire);
    if set_mode_any(if window { MODE_WINDOW } else { MODE_RECT }) {
        WINDOW_MODE.store(window, Ordering::Release);
    }
}

// ───────────── after the capture: put the file on the Desktop, like macOS ─────────────

/// Windows' Screenshots folder (where Win+PrintScreen and Snipping Tool auto-save go).
fn screenshots_dir() -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Screenshots, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(Into::into)
    }
}

fn clipboard_seq() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// State taken right before a native capture, to recognise its result.
pub struct Mark {
    dir: Option<std::path::PathBuf>,
    existing: std::collections::HashSet<std::ffi::OsString>,
    clip: u32,
}

impl Mark {
    pub fn now() -> Mark {
        let dir = screenshots_dir();
        let existing = dir
            .as_ref()
            .and_then(|d| std::fs::read_dir(d).ok())
            .map(|it| it.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        Mark { dir, existing, clip: clipboard_seq() }
    }

    /// A screenshot file Windows created since the mark (fully written).
    fn new_file(&self) -> Option<std::path::PathBuf> {
        let dir = self.dir.as_ref()?;
        let p = std::fs::read_dir(dir).ok()?.flatten().find(|e| {
            !self.existing.contains(&e.file_name())
                && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("png") || x.eq_ignore_ascii_case("jpg"))
        })?;
        let path = p.path();
        // Wait until the size stops changing.
        let mut last = u64::MAX;
        for _ in 0..20 {
            let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if len > 0 && len == last {
                return Some(path);
            }
            last = len;
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(path)
    }
}

/// After a native capture: move the file Windows saved into `dest_dir` with a
/// Mac-style name (`截圖 2026-12-19 15.04.05.png`), or save the clipboard image
/// there when Windows did not auto-save. `dest_dir = None` (clipboard-only
/// shortcut) removes Windows' auto-saved copy instead. Returns the saved path.
/// Cancelled captures (Esc) produce nothing.
pub fn collect(mark: &Mark, wait_for_overlay: bool, dest_dir: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    if wait_for_overlay {
        let give_up = Instant::now() + Duration::from_secs(300);
        while active() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let deadline = Instant::now() + Duration::from_millis(if wait_for_overlay { 2500 } else { 4000 });
    loop {
        if let Some(src) = mark.new_file() {
            let Some(dir) = dest_dir else {
                let _ = std::fs::remove_file(&src);
                return None;
            };
            let _ = std::fs::create_dir_all(dir);
            let dest = crate::next_path(dir);
            let dest = if src.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")) { dest.with_extension("jpg") } else { dest };
            let moved = std::fs::rename(&src, &dest).is_ok()
                || (std::fs::copy(&src, &dest).is_ok() && std::fs::remove_file(&src).is_ok());
            return moved.then_some(dest);
        }
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    // Auto-save is off in Snipping Tool: use what it put on the clipboard.
    let dir = dest_dir?;
    if clipboard_seq() == mark.clip {
        return None; // nothing captured (cancelled)
    }
    let png = crate::image::clipboard_png()?;
    let dest = crate::next_path(dir);
    crate::image::write_file(&dest, &png).ok().map(|_| dest)
}
