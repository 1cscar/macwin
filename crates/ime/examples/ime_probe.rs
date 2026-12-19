//! Print how the focused window's IME reacts to each way of switching.
//! `cargo run -p macwin-ime --example ime_probe -- "window title part" cn k:BC st`
//! With `IME_PROBE_FOREIGN=1` a running engine sees the keys as another program's (a remote tool's).
//! Steps: `k:`/`d:`/`u:` tap / press / release a vk (hex), `w:` wait ms, `st` state, `cn`/`en`/`imm` set or flip through IMM.
use macwin_ime::*;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn ctl(h: HWND, c: usize, v: isize) -> isize {
    let mut r = 0usize;
    unsafe { SendMessageTimeoutW(ImmGetDefaultIMEWnd(h), 0x283, WPARAM(c), LPARAM(v), SMTO_ABORTIFHUNG, 500, Some(&mut r)) };
    r as isize
}
fn st(h: HWND) -> String {
    format!("open={} conv={:#x} sent={:#x} {:?} layout={:x}", ctl(h, 5, 0), ctl(h, 1, 0), ctl(h, 3, 0), read_language(h), unsafe { GetKeyboardLayout(GetWindowThreadProcessId(h, None)).0 as usize })
}
fn key(vk: u16, up: bool) {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: if std::env::var_os("IME_PROBE_FOREIGN").is_some() { 0 } else { INJECT_TAG } } } };
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(25));
}
unsafe extern "system" fn find(h: HWND, l: LPARAM) -> BOOL {
    let (want, out) = &mut *(l.0 as *mut (String, HWND));
    let mut b = [0u16; 300];
    let n = GetWindowTextW(h, &mut b) as usize;
    if IsWindowVisible(h).as_bool() && String::from_utf16_lossy(&b[..n]).contains(want.as_str()) { *out = h; return BOOL(0); }
    BOOL(1)
}
fn main() {
    let mut f = (std::env::args().nth(1).unwrap(), HWND::default());
    unsafe {
        let _ = EnumWindows(Some(find), LPARAM(&mut f as *mut _ as isize));
        key(0xE8, false); key(0xE8, true);
        let _ = SetForegroundWindow(f.1);
    }
    std::thread::sleep(Duration::from_millis(600));
    if unsafe { GetForegroundWindow() } != f.1 { println!("window not in front"); return; }
    let h = focus_window();
    println!("start  {}", st(h));
    let mut bridge = ImeBridge::new();
    let hex = |v: &str| u16::from_str_radix(v, 16).unwrap();
    for a in std::env::args().skip(2) {
        // Never type into somebody else's window.
        if unsafe { GetForegroundWindow() } != f.1 {
            println!("window lost the front before {a}: stopping");
            for m in [0xA0, 0xA2] { key(m, true); }
            return;
        }
        let (c, v) = a.split_once(':').unwrap_or((&a, ""));
        match c {
            "k" => { key(hex(v), false); key(hex(v), true) }
            "d" => key(hex(v), false),
            "u" => key(hex(v), true),
            "w" => std::thread::sleep(Duration::from_millis(v.parse().unwrap())),
            "st" => println!("{v:<6} {}", st(h)),
            "cn" | "en" | "imm" => {
                let want = match c { "cn" => ImeLanguage::Chinese, "en" => ImeLanguage::English, _ => read_language(h).unwrap().flip() };
                let t = Instant::now();
                let ok = write_language(h, want);
                println!("imm {want:?} ok={ok} {:?}", t.elapsed());
            }
            // Type a UTF-16 code unit as text.
            "t" => {
                let c = hex(v);
                let i = [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|f| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: f, time: 0, dwExtraInfo: INJECT_TAG } } });
                unsafe { SendInput(&i, std::mem::size_of::<INPUT>() as i32) };
            }
            "tog" => println!("toggle -> {:?}", bridge.toggle("x")),
            "p" => type_punctuation(PunctKey { vk: hex(v), shift: Some(0xA0), option: false }, None),
            // Give the window the US keyboard.
            "us" => unsafe {
                let _ = PostMessageW(h, WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(0x0409_0409));
            },
            _ => panic!("{a}"),
        }
    }
}
