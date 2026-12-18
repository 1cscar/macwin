//! Floating thumbnail in the bottom-right corner after a capture.
//! Left-click → annotate; ignore it → it slides away and the file is saved.
//! Right-click saves immediately. Hovering keeps it open.

use crate::gdi::{rgb, MemImage};
use crate::image::{Image, Rect};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, FrameRect, GetMonitorInfoW,
    MonitorFromPoint, SetStretchBltMode, StretchBlt, HALFTONE, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbResult {
    Save,
    Annotate,
}

const TIMER_LIFE: usize = 1;
const TIMER_ANIM: usize = 2;
const PAD: i32 = 5;

static CURRENT: AtomicIsize = AtomicIsize::new(0);

struct State {
    img: MemImage,
    life_ms: u32,
    /// Final x and the current animated x.
    x_target: i32,
    x_now: i32,
    y: i32,
    w: i32,
    h: i32,
    leaving: bool,
    result: Option<ThumbResult>,
}

thread_local! {
    static ST: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Close a thumbnail that is still showing (its capture gets saved).
pub fn close_current() {
    let h = CURRENT.swap(0, Ordering::AcqRel);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = ST.with(|s| {
        let mut s = s.try_borrow_mut().ok()?;
        let st = s.as_mut()?;
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let white = CreateSolidBrush(rgb(255, 255, 255));
                let edge = CreateSolidBrush(rgb(191, 219, 254));
                let rc = RECT { left: 0, top: 0, right: st.w, bottom: st.h };
                FillRect(hdc, &rc, white);
                SetStretchBltMode(hdc, HALFTONE);
                let _ = StretchBlt(hdc, PAD, PAD, st.w - 2 * PAD, st.h - 2 * PAD, st.img.dc, 0, 0, st.img.width, st.img.height, SRCCOPY);
                FrameRect(hdc, &rc, edge);
                let _ = DeleteObject(HGDIOBJ(white.0));
                let _ = DeleteObject(HGDIOBJ(edge.0));
                let _ = EndPaint(hwnd, &ps);
            }
            WM_MOUSEMOVE => {
                // Hovering keeps the thumbnail alive.
                SetTimer(hwnd, TIMER_LIFE, st.life_ms, None);
            }
            WM_LBUTTONUP => st.result = Some(ThumbResult::Annotate),
            WM_RBUTTONUP | WM_CLOSE => st.result = Some(ThumbResult::Save),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if wp.0 == TIMER_LIFE => {
                let _ = KillTimer(hwnd, TIMER_LIFE);
                st.leaving = true;
                SetTimer(hwnd, TIMER_ANIM, 15, None);
            }
            WM_TIMER if wp.0 == TIMER_ANIM => {
                let screen_edge = st.x_target + st.w + 40;
                let step = (st.w / 8).max(6);
                if st.leaving {
                    st.x_now += step;
                    if st.x_now >= screen_edge {
                        st.result = Some(ThumbResult::Save);
                    }
                } else {
                    st.x_now = (st.x_now - step).max(st.x_target);
                    if st.x_now == st.x_target {
                        let _ = KillTimer(hwnd, TIMER_ANIM);
                    }
                }
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, st.x_now, st.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    });
    handled.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
}

/// Show the thumbnail near the bottom-right of the monitor under the cursor; blocks until done.
pub fn show(img: &Image, seconds: u32) -> ThumbResult {
    let Some(mem) = MemImage::new(img) else { return ThumbResult::Save };
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return ThumbResult::Save };
        let class = w!("MacWinThumb");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("MacWin 截圖縮圖"),
            WS_POPUP,
            0, 0, 10, 10,
            None, None, hinst, None,
        ) else {
            return ThumbResult::Save;
        };

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let work = Rect { x: wa.left, y: wa.top, w: wa.right - wa.left, h: wa.bottom - wa.top };
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (max_w, max_h) = (230.0 * scale, 150.0 * scale);
        let k = (max_w / img.width as f32).min(max_h / img.height as f32).min(1.0);
        let w = (img.width as f32 * k) as i32 + 2 * PAD;
        let h = (img.height as f32 * k) as i32 + 2 * PAD;
        let margin = (20.0 * scale) as i32;
        let x_target = work.x + work.w - w - margin;
        let y = work.y + work.h - h - margin;

        ST.with(|s| {
            *s.borrow_mut() = Some(State {
                img: mem,
                life_ms: seconds.clamp(1, 60) * 1000,
                x_target,
                x_now: work.x + work.w,
                y,
                w,
                h,
                leaving: false,
                result: None,
            })
        });
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, work.x + work.w, y, w, h, SWP_NOACTIVATE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        CURRENT.store(hwnd.0 as isize, Ordering::Release);
        SetTimer(hwnd, TIMER_ANIM, 15, None);
        SetTimer(hwnd, TIMER_LIFE, seconds.clamp(1, 60) * 1000, None);

        let mut msg = MSG::default();
        while ST.with(|s| s.borrow().as_ref().map(|s| s.result.is_none()).unwrap_or(false)) {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = CURRENT.compare_exchange(hwnd.0 as isize, 0, Ordering::AcqRel, Ordering::Acquire);
        let _ = DestroyWindow(hwnd);
    }
    ST.with(|s| s.borrow_mut().take()).and_then(|s| s.result).unwrap_or(ThumbResult::Save)
}
