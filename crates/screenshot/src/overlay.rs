//! Full-screen selection overlay (Cmd+Shift+4).
//!
//! Shows a frozen, dimmed snapshot of the desktop. Drag to select a region;
//! Space switches to window mode (hover highlights a window, click picks it);
//! Esc or right-click cancels.

use crate::capture::Desktop;
use crate::gdi::{rgb, unlock_foreground, MemImage};
use crate::image::Rect;
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, FillRect, FrameRect, InvalidateRect, SelectObject, SetBkMode,
    SetTextColor, TextOutW, CreateCompatibleDC, CLEARTYPE_QUALITY, DEFAULT_CHARSET, FW_SEMIBOLD,
    HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Selection {
    /// Virtual-screen rectangle.
    Region(Rect),
    Window(HWND, Rect),
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Region,
    Window,
}

struct State {
    bounds: Rect,
    bright: MemImage,
    dim: MemImage,
    windows: Vec<(HWND, Rect)>,
    mode: Mode,
    drag_from: Option<(i32, i32)>,
    cursor: (i32, i32),
    result: Option<Selection>,
}

thread_local! {
    static ST: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Visible top-level windows in z-order (topmost first), virtual-screen rects.
fn top_windows() -> Vec<(HWND, Rect)> {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<(HWND, Rect)>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowTextLengthW(h) == 0 {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        if cloaked != 0 {
            return true.into();
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, &mut class);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "MacWinOsd" | "MacWinThumb") {
            return true.into();
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
        let rect = Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top };
        if rect.w >= 40 && rect.h >= 30 {
            v.push((h, rect));
        }
        true.into()
    }
    let mut v = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn hovered(st: &State) -> Option<(HWND, Rect)> {
    let p = (st.cursor.0 + st.bounds.x, st.cursor.1 + st.bounds.y);
    st.windows.iter().find(|(_, r)| r.contains(p)).copied()
}

fn lparam_point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

unsafe fn paint(hwnd: HWND, st: &State) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let (w, h) = (st.bounds.w, st.bounds.h);
    let buf = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(buf, HGDIOBJ(bmp.0));
    let _ = BitBlt(buf, 0, 0, w, h, st.dim.dc, 0, 0, SRCCOPY);

    let sel: Option<Rect> = match st.mode {
        Mode::Region => st.drag_from.map(|a| Rect::from_points(a, st.cursor)),
        Mode::Window => hovered(st).map(|(_, r)| Rect { x: r.x - st.bounds.x, y: r.y - st.bounds.y, ..r }),
    };
    let blue = CreateSolidBrush(rgb(59, 130, 246));
    if let Some(r) = sel {
        let _ = BitBlt(buf, r.x, r.y, r.w, r.h, st.bright.dc, r.x, r.y, SRCCOPY);
        let thick = if st.mode == Mode::Window { 3 } else { 1 };
        for i in 0..thick {
            let rc = RECT { left: r.x - i, top: r.y - i, right: r.x + r.w + i, bottom: r.y + r.h + i };
            FrameRect(buf, &rc, blue);
        }
    }
    // Label: size while dragging, or a hint.
    let label = match (st.mode, sel) {
        (Mode::Region, Some(r)) => format!("{} × {}", r.w, r.h),
        (Mode::Region, None) => "拖曳選取範圍 · 空白鍵＝選取視窗 · Esc 取消".to_string(),
        (Mode::Window, _) => "點一下擷取視窗 · 空白鍵＝框選 · Esc 取消".to_string(),
    };
    let font = CreateFontW(-15, 0, 0, 0, FW_SEMIBOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32, 0, 0, CLEARTYPE_QUALITY.0 as u32, 0, w!("Microsoft JhengHei UI"));
    let of = SelectObject(buf, HGDIOBJ(font.0));
    let text: Vec<u16> = label.encode_utf16().collect();
    let tw = text.len() as i32 * 9 + 20;
    let (lx, ly) = (st.cursor.0 + 16, st.cursor.1 + 18);
    let bg = CreateSolidBrush(rgb(37, 99, 235));
    let lr = RECT { left: lx, top: ly, right: lx + tw.min(560), bottom: ly + 26 };
    FillRect(buf, &lr, bg);
    SetBkMode(buf, TRANSPARENT);
    SetTextColor(buf, rgb(255, 255, 255));
    let _ = TextOutW(buf, lx + 10, ly + 4, &text);
    SelectObject(buf, of);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteObject(HGDIOBJ(bg.0));
    let _ = DeleteObject(HGDIOBJ(blue.0));

    let _ = BitBlt(hdc, 0, 0, w, h, buf, 0, 0, SRCCOPY);
    SelectObject(buf, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(buf);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = ST.with(|s| {
        // Re-entrant messages (e.g. WM_CAPTURECHANGED from ReleaseCapture) go to DefWindowProc.
        let mut s = s.try_borrow_mut().ok()?;
        let st = s.as_mut()?;
        match msg {
            WM_PAINT => paint(hwnd, st),
            WM_ERASEBKGND => {}
            WM_SETCURSOR => {
                let cur = if st.mode == Mode::Region { IDC_CROSS } else { IDC_HAND };
                if let Ok(c) = LoadCursorW(None, cur) {
                    SetCursor(c);
                }
            }
            WM_MOUSEMOVE => {
                st.cursor = lparam_point(lp);
                let _ = InvalidateRect(hwnd, None, false);
            }
            WM_LBUTTONDOWN => {
                st.cursor = lparam_point(lp);
                match st.mode {
                    Mode::Region => {
                        st.drag_from = Some(st.cursor);
                        SetCapture(hwnd);
                    }
                    Mode::Window => {
                        if let Some((h, r)) = hovered(st) {
                            st.result = Some(Selection::Window(h, r));
                        }
                    }
                }
            }
            WM_LBUTTONUP => {
                if let (Mode::Region, Some(a)) = (st.mode, st.drag_from.take()) {
                    let _ = ReleaseCapture();
                    let r = Rect::from_points(a, lparam_point(lp));
                    if r.w >= 3 && r.h >= 3 {
                        st.result = Some(Selection::Region(Rect { x: r.x + st.bounds.x, y: r.y + st.bounds.y, ..r }));
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            WM_RBUTTONDOWN => st.result = Some(Selection::Cancel),
            WM_KEYDOWN => match wp.0 as u16 {
                0x1B => st.result = Some(Selection::Cancel),
                0x20 if st.drag_from.is_none() => {
                    st.mode = if st.mode == Mode::Region { Mode::Window } else { Mode::Region };
                    let _ = InvalidateRect(hwnd, None, false);
                    // Refresh the cursor immediately.
                    let _ = PostMessageW(hwnd, WM_SETCURSOR, WPARAM(hwnd.0 as usize), LPARAM(1));
                }
                _ => {}
            },
            WM_ACTIVATE if wp.0 & 0xFFFF == 0 => {} // stays topmost; keep going
            _ => return None,
        }
        Some(())
    });
    match handled {
        Some(()) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Run the selector modally on the current thread.
pub fn select(desk: &Desktop, window_mode: bool) -> Selection {
    let (Some(bright), Some(dim)) = (MemImage::new(&desk.image), MemImage::new(&desk.image.dimmed(150))) else {
        return Selection::Cancel;
    };
    let windows = top_windows();
    let mut pt = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    ST.with(|s| {
        *s.borrow_mut() = Some(State {
            bounds: desk.bounds,
            bright,
            dim,
            windows,
            mode: if window_mode { Mode::Window } else { Mode::Region },
            drag_from: None,
            cursor: (pt.x - desk.bounds.x, pt.y - desk.bounds.y),
            result: None,
        })
    });

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return Selection::Cancel };
        let class = w!("MacWinSelect");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let b = desk.bounds;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("MacWin 截圖"),
            WS_POPUP,
            b.x, b.y, b.w, b.h,
            None, None, hinst, None,
        ) else {
            return Selection::Cancel;
        };
        let _ = ShowWindow(hwnd, SW_SHOW);
        unlock_foreground();
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);

        let mut msg = MSG::default();
        loop {
            if ST.with(|s| s.borrow().as_ref().map(|s| s.result.is_some()).unwrap_or(true)) {
                break;
            }
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = DestroyWindow(hwnd);
    }
    ST.with(|s| s.borrow_mut().take()).and_then(|s| s.result).unwrap_or(Selection::Cancel)
}
