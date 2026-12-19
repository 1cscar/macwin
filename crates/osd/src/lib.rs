//! MacWin OSD — a blue capsule with white text, like the macOS input-source badge.
//! The language badge sits under the text caret; other messages are mid-screen.
//!
//! The window lives on whichever thread calls [`Osd::create`]; that thread must
//! pump messages (timers drive the fade).

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush, GetMonitorInfoW,
    GetTextExtentPoint32W, MonitorFromPoint, MonitorFromWindow, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA,
    AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_BOLD, HBITMAP,
    HDC, HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetForegroundWindow, KillTimer, RegisterClassW, SetTimer, SetWindowPos,
    ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsdMessage {
    Enabled,
    Disabled,
}

impl OsdMessage {
    pub fn text(self) -> &'static str {
        match self {
            Self::Enabled => "MacWin 已啟用",
            Self::Disabled => "MacWin 已停用",
        }
    }
}

/// Text caret in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub x: i32,
    pub top: i32,
    pub bottom: i32,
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
/// macOS accent blue (RGB).
const BLUE: [f32; 3] = [0.0, 122.0, 255.0];

thread_local! {
    /// Current opacity, for the fade.
    static ALPHA: Cell<u8> = const { Cell::new(0) };
}

pub struct Osd {
    hwnd: HWND,
    pub config: OsdConfig,
}

fn font(px: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32,
            FF_DONTCARE.0 as u32, w!("Microsoft JhengHei UI"),
        )
    }
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_TIMER {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if wp.0 == TIMER_HOLD {
        let _ = KillTimer(hwnd, TIMER_HOLD);
        SetTimer(hwnd, TIMER_FADE, 16, None);
    } else if wp.0 == TIMER_FADE {
        let a = ALPHA.get().saturating_sub(26);
        ALPHA.set(a);
        if a == 0 {
            let _ = KillTimer(hwnd, TIMER_FADE);
            let _ = ShowWindow(hwnd, SW_HIDE);
        } else {
            let _ = UpdateLayeredWindow(hwnd, None, None, None, None, None, COLORREF(0), Some(&blend(a)), ULW_ALPHA);
        }
    }
    LRESULT(0)
}

/// How much of the pixel at (x, y) lies inside a w×h capsule (0–1).
fn capsule(x: i32, y: i32, w: i32, h: i32) -> f32 {
    let r = h as f32 / 2.0;
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let cx = px.clamp(r, (w as f32 - r).max(r));
    let d = ((px - cx).powi(2) + (py - r).powi(2)).sqrt();
    (r - d + 0.5).clamp(0.0, 1.0)
}

/// A capsule bitmap (premultiplied BGRA) selected into its own DC.
struct Picture {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Picture {
    unsafe fn draw(text: &[u16], w: i32, h: i32, px: i32) -> Option<Picture> {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        // White on black: each pixel's brightness is how much the glyph covers it.
        let f = font(px);
        let of = SelectObject(dc, HGDIOBJ(f.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
        DrawTextW(dc, &mut text.to_vec(), &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        SelectObject(dc, of);
        let _ = DeleteObject(HGDIOBJ(f.0));
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts_mut(bits as *mut [u8; 4], (w * h) as usize);
        for (i, p) in pixels.iter_mut().enumerate() {
            let glyph = p[1] as f32 / 255.0;
            let a = capsule(i as i32 % w, i as i32 / w, w, h);
            let mix = |c: f32| ((c + (255.0 - c) * glyph) * a).round() as u8;
            *p = [mix(BLUE[2]), mix(BLUE[1]), mix(BLUE[0]), (255.0 * a).round() as u8];
        }
        Some(Picture { dc, bmp, old })
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

unsafe fn text_width(text: &[u16], px: i32) -> i32 {
    let dc = CreateCompatibleDC(None);
    let f = font(px);
    let of = SelectObject(dc, HGDIOBJ(f.0));
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, text, &mut sz);
    SelectObject(dc, of);
    let _ = DeleteObject(HGDIOBJ(f.0));
    let _ = DeleteDC(dc);
    sz.cx
}

/// Top-left corner of a w×h badge: centred under the caret, above it when there
/// is no room below, always inside `area`.
fn place(c: Caret, w: i32, h: i32, gap: i32, area: RECT) -> (i32, i32) {
    let x = (c.x - w / 2).clamp(area.left, (area.right - w).max(area.left));
    let below = c.bottom + gap;
    let y = if below + h <= area.bottom { below } else { c.top - gap - h };
    (x, y.clamp(area.top, (area.bottom - h).max(area.top)))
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

    /// Show a message mid-screen on the foreground window's monitor.
    pub fn show_text(&self, text: &str) {
        self.paint(text, None, 40, 17);
    }

    /// Show the input language at the caret, or mid-screen when it is unknown.
    pub fn show_badge(&self, text: &str, caret: Option<Caret>) {
        match caret {
            Some(_) => self.paint(text, caret, 24, 12),
            None => self.paint(text, None, 48, 24),
        }
    }

    /// `height` and `font` are in 96-dpi pixels.
    fn paint(&self, text: &str, caret: Option<Caret>, height: i32, font: i32) {
        if !self.config.enabled {
            return;
        }
        unsafe {
            let mon = match caret {
                Some(c) => MonitorFromPoint(POINT { x: c.x, y: c.bottom }, MONITOR_DEFAULTTONEAREST),
                None => MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST),
            };
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let (mut dpi, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
            let scale = |v: i32| v * dpi.max(96) as i32 / 96;

            let wide: Vec<u16> = text.encode_utf16().collect();
            let (h, px) = (scale(height), scale(font));
            let w = (text_width(&wide, px) + h * 3 / 4).max(h * 13 / 10);
            let Some(pic) = Picture::draw(&wide, w, h, px) else { return };
            let wa = mi.rcWork;
            let (x, y) = match caret {
                Some(c) => place(c, w, h, scale(4), wa),
                None => (wa.left + (wa.right - wa.left - w) / 2, wa.top + (wa.bottom - wa.top - h) / 2),
            };
            let hwnd = self.hwnd;
            let _ = KillTimer(hwnd, TIMER_FADE);
            ALPHA.set(255);
            let _ = UpdateLayeredWindow(
                hwnd, None, Some(&POINT { x, y }), Some(&SIZE { cx: w, cy: h }), pic.dc, Some(&POINT::default()),
                COLORREF(0), Some(&blend(255)), ULW_ALPHA,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            SetTimer(hwnd, TIMER_HOLD, self.config.duration_ms.max(100), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RECT = RECT { left: 0, top: 0, right: 1000, bottom: 800 };

    #[test]
    fn badge_sits_under_the_caret_and_stays_on_screen() {
        assert_eq!(place(Caret { x: 500, top: 100, bottom: 120 }, 30, 24, 4, AREA), (485, 124));
        assert_eq!(place(Caret { x: 2, top: 100, bottom: 120 }, 30, 24, 4, AREA), (0, 124));
        // No room below: above the line.
        assert_eq!(place(Caret { x: 500, top: 770, bottom: 790 }, 30, 24, 4, AREA), (485, 742));
    }

    #[test]
    fn capsule_has_round_ends() {
        assert_eq!(capsule(0, 0, 40, 20), 0.0);
        assert!(capsule(20, 0, 40, 20) > 0.99);
        assert_eq!(capsule(20, 10, 40, 20), 1.0);
    }
}
