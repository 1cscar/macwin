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
    let mut v: Vec<INPUT> = vks.iter().map(|&k| key(k, false)).collect();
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
