//! Mouse-click ripples while recording: a low-level mouse hook spawns a small
//! click-through circle at each click that fades out. It is a real on-screen
//! window, so the screen capture records it too.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateEllipticRgn, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HGDIOBJ,
    PAINTSTRUCT, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: i32 = 44;
const WM_CLICK: u32 = WM_APP + 7;
static TID: AtomicU32 = AtomicU32::new(0);

struct Ripple {
    hwnd: HWND,
    alpha: u8,
    right: bool,
}

thread_local! {
    static RIPPLES: RefCell<Vec<Ripple>> = const { RefCell::new(Vec::new()) };
}

pub struct Clicks {
    tid: u32,
    thread: Option<JoinHandle<()>>,
}

impl Clicks {
    pub fn start() -> Option<Clicks> {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("macwin-clicks".into())
            .spawn(move || unsafe { run(tx) })
            .ok()?;
        let tid = rx.recv().ok()?;
        Some(Clicks { tid, thread: Some(thread) })
    }
}

impl Drop for Clicks {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let msg = wp.0 as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
            let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let packed = ((m.pt.x as u32 as u64) & 0xFFFF_FFFF) | ((m.pt.y as u32 as u64) << 32);
            let _ = PostThreadMessageW(TID.load(Ordering::Acquire), WM_CLICK, WPARAM(packed as usize), LPARAM((msg == WM_RBUTTONDOWN) as isize));
        }
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let right = RIPPLES.with(|r| r.borrow().iter().find(|x| x.hwnd == hwnd).map(|x| x.right).unwrap_or(false));
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let color = if right { COLORREF(0x00_44_44_EF) } else { COLORREF(0x00_EB_63_25) };
            let b = CreateSolidBrush(color);
            FillRect(hdc, &RECT { left: 0, top: 0, right: SIZE, bottom: SIZE }, b);
            let _ = DeleteObject(HGDIOBJ(b.0));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            let done = RIPPLES.with(|r| {
                let mut r = r.borrow_mut();
                let Some(x) = r.iter_mut().find(|x| x.hwnd == hwnd) else { return true };
                x.alpha = x.alpha.saturating_sub(14);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), x.alpha, LWA_ALPHA);
                x.alpha == 0
            });
            if done {
                let _ = KillTimer(hwnd, 1);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn show(x: i32, y: i32, right: bool) {
    let Ok(hinst) = GetModuleHandleW(None) else { return };
    // Reuse a faded window, or make a new one.
    let hwnd = RIPPLES.with(|r| r.borrow().iter().find(|x| x.alpha == 0).map(|x| x.hwnd));
    let hwnd = match hwnd {
        Some(h) => h,
        None => {
            let Ok(h) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("MacWinClick"),
                w!(""),
                WS_POPUP,
                0, 0, SIZE, SIZE,
                None, None, hinst, None,
            ) else {
                return;
            };
            SetWindowRgn(h, CreateEllipticRgn(0, 0, SIZE + 1, SIZE + 1), false);
            RIPPLES.with(|r| r.borrow_mut().push(Ripple { hwnd: h, alpha: 0, right }));
            h
        }
    };
    RIPPLES.with(|r| {
        if let Some(x) = r.borrow_mut().iter_mut().find(|x| x.hwnd == hwnd) {
            x.alpha = 150;
            x.right = right;
        }
    });
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 150, LWA_ALPHA);
    let _ = SetWindowPos(hwnd, HWND_TOPMOST, x - SIZE / 2, y - SIZE / 2, SIZE, SIZE, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, true);
    SetTimer(hwnd, 1, 30, None);
}

unsafe fn run(ready: std::sync::mpsc::Sender<u32>) {
    let tid = GetCurrentThreadId();
    TID.store(tid, Ordering::Release);
    if let Ok(hinst) = GetModuleHandleW(None) {
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: w!("MacWinClick"), ..Default::default() };
        RegisterClassW(&wc);
    }
    let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), GetModuleHandleW(None).unwrap_or_default(), 0);
    // Make sure the message queue exists before anyone posts to it.
    let mut msg = MSG::default();
    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    let _ = ready.send(tid);
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if msg.hwnd.0.is_null() && msg.message == WM_CLICK {
            let x = (msg.wParam.0 as u64 & 0xFFFF_FFFF) as u32 as i32;
            let y = ((msg.wParam.0 as u64) >> 32) as u32 as i32;
            show(x, y, msg.lParam.0 != 0);
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if let Ok(h) = hook {
        let _ = UnhookWindowsHookEx(h);
    }
    RIPPLES.with(|r| {
        for x in r.borrow_mut().drain(..) {
            let _ = DestroyWindow(x.hwnd);
        }
    });
}
