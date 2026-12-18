//! Drives the Cmd+Shift+4 flow with synthetic mouse input:
//! drag a region, then click the thumbnail. Prints the Outcome.
use macwin_screenshot::{run, CaptureMode, ScreenshotConfig};
use std::{thread, time::Duration};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect, SetCursorPos};

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } };
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}

fn main() {
    let dir = std::env::args().nth(1).expect("out dir");
    let click_thumb = std::env::args().nth(2).as_deref() == Some("click");
    thread::spawn(move || unsafe {
        thread::sleep(Duration::from_millis(700));
        let _ = SetCursorPos(200, 150);
        mouse(MOUSEEVENTF_LEFTDOWN);
        for i in 1..=20 {
            let _ = SetCursorPos(200 + i * 20, 150 + i * 12);
            thread::sleep(Duration::from_millis(15));
        }
        mouse(MOUSEEVENTF_LEFTUP);
        println!("drag done");
        if click_thumb {
            thread::sleep(Duration::from_millis(900));
            let h = FindWindowW(windows::core::w!("MacWinThumb"), None).unwrap_or_default();
            let mut r = Default::default();
            let _ = GetWindowRect(h, &mut r);
            println!("thumb rect {:?}", r);
            let _ = SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            mouse(MOUSEEVENTF_LEFTDOWN);
            mouse(MOUSEEVENTF_LEFTUP);
        }
    });
    let cfg = ScreenshotConfig { save_dir: dir, thumbnail_seconds: 2, copy_clipboard: true, ..Default::default() };
    let t = std::time::Instant::now();
    println!("{:?} after {:?}", run(CaptureMode::Region, false, &cfg), t.elapsed());
}
