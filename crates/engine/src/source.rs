//! Which input device is in use: a local keyboard/mouse, or the virtual one of
//! a remote-control tool (a Mac on the other end sends ⌘ as Win and ⌥ as Alt).
//!
//! A low-level hook does not say which device a key came from, and Raw Input
//! never reports keys the hook swallowed. So we track the device behind the most
//! recent *visible* input (mouse, typing); the machine re-reads held ⌘/⌥ when
//! the answer changes.

use macwin_ime::INJECT_TAG;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows::core::{w, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetAttributes, HIDD_ATTRIBUTES};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE,
    RIDI_DEVICENAME, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, HWND_MESSAGE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WNDCLASSW,
};

/// USB vendor ids of remote-control tools' virtual keyboards.
const REMOTE_VENDORS: &[u16] = &[
    0x5E2A, // NetEase UU Remote (UUYCInput)
];

const MOUSE: u16 = 2;
const KEYBOARD: u16 = 6;

static REMOTE: AtomicBool = AtomicBool::new(false);
static INJECTING_TOOL: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static OWN_IN_FRONT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static DEVICES: RefCell<HashMap<isize, bool>> = RefCell::new(HashMap::new());
}

/// The last input came from a remote-control tool.
pub fn remote() -> bool {
    // `MACWIN_TEST_REMOTE=0|1` pins the answer for the end-to-end tests.
    static PINNED: OnceLock<Option<bool>> = OnceLock::new();
    PINNED
        .get_or_init(|| std::env::var("MACWIN_TEST_REMOTE").ok().map(|v| v == "1"))
        .unwrap_or_else(|| REMOTE.load(Ordering::Relaxed))
}

/// A remote-control tool that types through SendInput is running.
pub fn injecting_tool() -> bool {
    INJECTING_TOOL.load(Ordering::Relaxed)
}

pub fn set_injecting_tool(on: bool) {
    if INJECTING_TOOL.swap(on, Ordering::Relaxed) != on && crate::debug_keys() {
        eprintln!("remote tool typing through SendInput: {on}");
    }
}

pub fn start() {
    let _ = std::thread::Builder::new().name("macwin-source".into()).spawn(|| unsafe { run() });
}

/// Windows skips a process's own low-level keyboard hook while that process is in
/// front and listens to keyboard Raw Input, so stop listening then.
pub fn own_window_in_front(own: bool) {
    if OWN_IN_FRONT.swap(own, Ordering::SeqCst) == own {
        return;
    }
    let hwnd = WINDOW.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe { listen(HWND(hwnd as *mut _), KEYBOARD, !own) };
    }
}

unsafe fn listen(hwnd: HWND, usage: u16, on: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: if on { RIDEV_INPUTSINK | RIDEV_DEVNOTIFY } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    let r = RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
    if crate::debug_keys() {
        eprintln!("raw input usage {usage} on={on}: {r:?}");
    }
}

unsafe fn run() {
    let Ok(inst) = GetModuleHandleW(None) else { return };
    let class = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: inst.into(), lpszClassName: w!("MacWinSource"), ..Default::default() };
    RegisterClassW(&class);
    let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("MacWinSource"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, inst, None) else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    listen(hwnd, KEYBOARD, !OWN_IN_FRONT.load(Ordering::SeqCst));
    watch_mouse(hwnd);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        DispatchMessageW(&msg);
    }
}

/// The mouse is only worth listening to while a remote tool's device exists.
unsafe fn watch_mouse(hwnd: HWND) {
    let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut n = 0u32;
    GetRawInputDeviceList(None, &mut n, size);
    let mut list = vec![RAWINPUTDEVICELIST::default(); n as usize + 8];
    let mut cap = list.len() as u32;
    let got = GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut cap, size);
    let present = got != u32::MAX && list[..(got as usize).min(list.len())].iter().any(|d| is_remote(d.hDevice));
    listen(hwnd, MOUSE, present);
    if !present {
        REMOTE.store(false, Ordering::Relaxed);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => on_input(HRAWINPUT(lp.0 as *mut _)),
        WM_INPUT_DEVICE_CHANGE => {
            // Handles are reused: forget this one, then look again. (wp 1 = arrival, which
            // registering also reports for every existing device: only act on remote ones.)
            let h = HANDLE(lp.0 as *mut _);
            let was = DEVICES.with(|d| d.borrow_mut().remove(&lp.0)).unwrap_or(false);
            if (wp.0 == 1 && is_remote(h) && !MOUSE_ON.swap(true, Ordering::Relaxed)) || (wp.0 == 2 && was) {
                MOUSE_ON.store(wp.0 == 1, Ordering::Relaxed);
                watch_mouse(hwnd);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Mouse events Windows makes up for touch and pen.
const TOUCH_MOUSE: u32 = 0xFF51_5700;

static MOUSE_ON: AtomicBool = AtomicBool::new(false);

unsafe fn on_input(h: HRAWINPUT) {
    let mut raw = RAWINPUT::default();
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let head = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let got = GetRawInputData(h, RID_INPUT, Some(&mut raw as *mut _ as *mut _), &mut size, head);
    if got == u32::MAX || got == 0 {
        return;
    }
    let extra = match raw.header.dwType {
        t if t == RIM_TYPEMOUSE.0 => raw.data.mouse.ulExtraInformation,
        t if t == RIM_TYPEKEYBOARD.0 => raw.data.keyboard.ExtraInformation,
        _ => return,
    };
    if extra as usize == INJECT_TAG {
        return;
    }
    let remote = if !raw.header.hDevice.0.is_null() {
        is_remote(raw.header.hDevice)
    } else if raw.header.dwType == RIM_TYPEMOUSE.0 && extra & 0xFFFF_FF00 != TOUCH_MOUSE {
        // UU Remote types on its virtual keyboard but injects the mouse. (We only
        // listen to the mouse at all while that keyboard exists.)
        true
    } else {
        return; // keys injected by some program say nothing about the source
    };
    if REMOTE.load(Ordering::Relaxed) != remote {
        REMOTE.store(remote, Ordering::Relaxed);
        if crate::debug_keys() {
            eprintln!("source: {}", if remote { "remote" } else { "local" });
        }
    }
}

unsafe fn is_remote(h: HANDLE) -> bool {
    let key = h.0 as isize;
    if let Some(r) = DEVICES.with(|d| d.borrow().get(&key).copied()) {
        return r;
    }
    let r = vendor(h).is_some_and(|v| REMOTE_VENDORS.contains(&v));
    DEVICES.with(|d| d.borrow_mut().insert(key, r));
    r
}

unsafe fn vendor(h: HANDLE) -> Option<u16> {
    let mut name = [0u16; 512];
    let mut len = name.len() as u32 - 1;
    let got = GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, Some(name.as_mut_ptr() as *mut _), &mut len);
    if got == u32::MAX || got == 0 {
        return None;
    }
    // No access rights needed to read the attributes.
    let file = CreateFileW(PCWSTR(name.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
    let mut a = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
    let ok = HidD_GetAttributes(file, &mut a).as_bool();
    let _ = CloseHandle(file);
    ok.then_some(a.VendorID)
}
