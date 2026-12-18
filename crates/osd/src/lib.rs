//! MacWin OSD — the centre-screen 「中 / A」 badge (white card, blue glyph, fades out).
//!
//! The window lives on whichever thread calls [`Osd::create`]; that thread must
//! pump messages (timers drive the fade).

use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
    DrawTextW, EndPaint, GetMonitorInfoW, GetTextExtentPoint32W, GetDC, MonitorFromWindow,
    ReleaseDC, RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, PS_SOLID,
    TRANSPARENT, FW_BOLD, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
    CLEARTYPE_QUALITY, FF_DONTCARE, HGDIOBJ, InvalidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetForegroundWindow, KillTimer, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, HWND_TOPMOST, LWA_ALPHA,
    SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsdMessage {
    Chinese,
    LatinA,
    Enabled,
    Disabled,
    Recording,
}

impl OsdMessage {
    pub fn text(self) -> &'static str {
        match self {
            Self::Chinese => "中",
            Self::LatinA => "A",
            Self::Enabled => "MacWin 已啟用",
            Self::Disabled => "MacWin 已停用",
            Self::Recording => "● 錄影中",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OsdConfig {
    /// Show the overlay at all.
    pub enabled: bool,
    /// How long the overlay stays fully visible (ms) before fading.
    pub duration_ms: u32,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self { enabled: true, duration_ms: 700 }
    }
}

const TIMER_HOLD: usize = 1;
const TIMER_FADE: usize = 2;
const MAX_ALPHA: u8 = 240;

struct State {
    text: Vec<u16>,
    alpha: u8,
    big: bool,
    scale: f32,
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { text: vec![], alpha: 0, big: true, scale: 1.0 }) };
}

pub struct Osd {
    hwnd: HWND,
    pub config: OsdConfig,
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn font(px: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32,
            FF_DONTCARE.0 as u32, w!("Microsoft JhengHei UI"),
        )
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            STATE.with(|s| {
                let s = s.borrow();
                let mut rc = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
                let r = (22.0 * s.scale) as i32;
                let brush = CreateSolidBrush(rgb(255, 255, 255));
                let pen = CreatePen(PS_SOLID, (2.0 * s.scale).max(1.0) as i32, rgb(191, 219, 254));
                let ob = SelectObject(hdc, HGDIOBJ(brush.0));
                let op = SelectObject(hdc, HGDIOBJ(pen.0));
                let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
                SelectObject(hdc, ob);
                SelectObject(hdc, op);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                let _ = DeleteObject(HGDIOBJ(pen.0));
                let f = font(((if s.big { 84.0 } else { 30.0 }) * s.scale) as i32);
                let of = SelectObject(hdc, HGDIOBJ(f.0));
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, rgb(37, 99, 235));
                let mut text = s.text.clone();
                DrawTextW(hdc, &mut text, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(hdc, of);
                let _ = DeleteObject(HGDIOBJ(f.0));
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == TIMER_HOLD {
                let _ = KillTimer(hwnd, TIMER_HOLD);
                SetTimer(hwnd, TIMER_FADE, 16, None);
            } else if wp.0 == TIMER_FADE {
                let a = STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.alpha = s.alpha.saturating_sub(24);
                    s.alpha
                });
                if a == 0 {
                    let _ = KillTimer(hwnd, TIMER_FADE);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                } else {
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), a, LWA_ALPHA);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl Osd {
    /// Create the (hidden) overlay window on the current thread.
    pub fn create(config: OsdConfig) -> Option<Osd> {
        unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null()).ok()?;
            let class = w!("MacWinOsd");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                class,
                w!("MacWin OSD"),
                WS_POPUP,
                0, 0, 10, 10,
                None, None, hinst, None,
            )
            .ok()?;
            Some(Osd { hwnd, config })
        }
    }

    pub fn show(&self, msg: OsdMessage) {
        self.show_text(msg.text());
    }

    /// Show `text` centred on the monitor of the foreground window.
    pub fn show_text(&self, text: &str) {
        if !self.config.enabled {
            return;
        }
        unsafe {
            let hwnd = self.hwnd;
            let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let scale = dpi as f32 / 96.0;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let big = text.chars().count() <= 2;
            let (w, h) = if big {
                let side = (150.0 * scale) as i32;
                (side, side)
            } else {
                let hdc = GetDC(hwnd);
                let f = font((30.0 * scale) as i32);
                let of = SelectObject(hdc, HGDIOBJ(f.0));
                let mut sz = SIZE::default();
                let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
                SelectObject(hdc, of);
                let _ = DeleteObject(HGDIOBJ(f.0));
                ReleaseDC(hwnd, hdc);
                (sz.cx + (64.0 * scale) as i32, (84.0 * scale) as i32)
            };
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.text = wide;
                s.big = big;
                s.scale = scale;
                s.alpha = MAX_ALPHA;
            });
            let wa = mi.rcWork;
            let x = wa.left + (wa.right - wa.left - w) / 2;
            let y = wa.top + (wa.bottom - wa.top - h) / 2;
            let r = (22.0 * scale) as i32;
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
            SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r), true);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), MAX_ALPHA, LWA_ALPHA);
            let _ = KillTimer(hwnd, TIMER_FADE);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(hwnd, None, true);
            SetTimer(hwnd, TIMER_HOLD, self.config.duration_ms.max(100), None);
        }
    }
}
