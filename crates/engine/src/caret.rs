//! Where the text caret is on screen, for the language badge.
//!
//! Asking another program can take a while (or hang), so it runs on its own
//! thread and the language switch never waits for it.

use crate::{Cmd, SHARED};
pub use macwin_osd::Caret;
use std::sync::{mpsc, Mutex};
use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::{BOOL, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, CUIAutomation8, IAccessible, IUIAutomation, IUIAutomation2, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, TextUnit_Character, UIA_TextPattern2Id, UIA_TextPatternId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO, OBJID_CARET,
};

static REQUESTS: Mutex<Option<mpsc::Sender<&'static str>>> = Mutex::new(None);

pub fn start() {
    let (tx, rx) = mpsc::channel::<&'static str>();
    *REQUESTS.lock().unwrap() = Some(tx);
    let _ = std::thread::Builder::new().name("macwin-caret".into()).spawn(move || {
        let uia = unsafe { automation() };
        while let Ok(mut text) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                text = newer;
            }
            let t = std::time::Instant::now();
            let (how, caret) = unsafe { locate(uia.as_ref()) };
            if crate::debug_keys() {
                eprintln!("badge {text}: {how} {caret:?} in {:?}", t.elapsed());
            }
            if let Some(sh) = SHARED.get() {
                sh.post(Cmd::Badge(text, caret));
            }
        }
    });
}

/// Show the language badge at the caret (or mid-screen when there is none).
pub fn show_badge(text: &'static str) {
    if let Some(tx) = REQUESTS.lock().unwrap().as_ref() {
        let _ = tx.send(text);
    }
}

unsafe fn automation() -> Option<IUIAutomation> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
    if let Ok(u) = uia.cast::<IUIAutomation2>() {
        let _ = u.SetConnectionTimeout(150);
        let _ = u.SetTransactionTimeout(150);
    }
    Some(uia)
}

unsafe fn locate(uia: Option<&IUIAutomation>) -> (&'static str, Option<Caret>) {
    let fg = GetForegroundWindow();
    let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let _ = GetGUIThreadInfo(GetWindowThreadProcessId(fg, None), &mut gi);
    if let Some(c) = system_caret(&gi) {
        return ("system", Some(c));
    }
    let focus = if gi.hwndFocus.0.is_null() { fg } else { gi.hwndFocus };
    if let Some(c) = accessible_caret(focus) {
        return ("accessible", Some(c));
    }
    match uia.and_then(|u| uia_caret(u)) {
        Some(c) => ("uia", Some(c)),
        None => ("none", None),
    }
}

fn usable(x: i32, y: i32, height: i32) -> Option<Caret> {
    (height > 0 && height < 400 && (x, y) != (0, 0)).then_some(Caret { x, top: y, bottom: y + height })
}

unsafe fn system_caret(gi: &GUITHREADINFO) -> Option<Caret> {
    if gi.hwndCaret.0.is_null() || gi.rcCaret.bottom <= gi.rcCaret.top {
        return None;
    }
    // The rectangle is in the window's own DPI; screen positions are real pixels.
    let (mut mx, mut my) = (96u32, 96u32);
    let _ = GetDpiForMonitor(MonitorFromWindow(gi.hwndCaret, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut mx, &mut my);
    let own = GetDpiForWindow(gi.hwndCaret).max(1) as i32;
    let scale = |v: i32| v * mx as i32 / own;
    let mut p = POINT { x: scale(gi.rcCaret.left), y: scale(gi.rcCaret.top) };
    if !ClientToScreen(gi.hwndCaret, &mut p).as_bool() {
        return None;
    }
    usable(p.x, p.y, scale(gi.rcCaret.bottom - gi.rcCaret.top))
}

unsafe fn accessible_caret(hwnd: HWND) -> Option<Caret> {
    let mut obj = std::ptr::null_mut();
    AccessibleObjectFromWindow(hwnd, OBJID_CARET.0 as u32, &IAccessible::IID, &mut obj).ok()?;
    if obj.is_null() {
        return None;
    }
    let acc = IAccessible::from_raw(obj);
    let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
    acc.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(0i32)).ok()?;
    usable(x, y, h)
}

unsafe fn uia_caret(uia: &IUIAutomation) -> Option<Caret> {
    let el = uia.GetFocusedElement().ok()?;
    if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id) {
        let mut active = BOOL(0);
        if let Some(c) = p.GetCaretRange(&mut active).ok().and_then(|r| range_caret(&r)) {
            return Some(c);
        }
    }
    if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
        if let Some(c) = p.GetSelection().ok().and_then(|s| s.GetElement(0).ok()).and_then(|r| range_caret(&r)) {
            return Some(c);
        }
    }
    // A one-line field: its left edge is close enough.
    let r: RECT = el.CurrentBoundingRectangle().ok()?;
    let h = r.bottom - r.top;
    let one_line = h <= 64 * GetDpiForWindow(GetForegroundWindow()).max(96) as i32 / 96;
    if one_line { usable(r.left + h / 2, r.top, h) } else { None }
}

unsafe fn range_caret(r: &IUIAutomationTextRange) -> Option<Caret> {
    if let Some(c) = first_rect(r.GetBoundingRectangles().ok()?) {
        return Some(c);
    }
    // An empty range has no rectangle: use the character after the caret.
    let r = r.Clone().ok()?;
    r.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
    first_rect(r.GetBoundingRectangles().ok()?)
}

/// First of the [left, top, width, height, …] doubles; frees the array.
unsafe fn first_rect(a: *mut SAFEARRAY) -> Option<Caret> {
    if a.is_null() {
        return None;
    }
    let mut out = None;
    let n = match (SafeArrayGetLBound(a, 1), SafeArrayGetUBound(a, 1)) {
        (Ok(l), Ok(u)) => u - l + 1,
        _ => 0,
    };
    let mut data = std::ptr::null_mut();
    if n >= 4 && SafeArrayAccessData(a, &mut data).is_ok() {
        let v = std::slice::from_raw_parts(data as *const f64, 4);
        out = usable(v[0] as i32, v[1] as i32, v[3] as i32);
        let _ = SafeArrayUnaccessData(a);
    }
    let _ = SafeArrayDestroy(a);
    out
}
